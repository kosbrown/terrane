//! The build plan (plan 2.5 "Build driver" steps 1-3, 2.9, 2.10).
//!
//! Owner: B2. [`BuildPlan::new`] is pure: it reads the graph, the registry and the profile and
//! plans one reference tile of every output with the engine's planner. It gives:
//!
//! - the **Output nodes** of the build and the layers each one stores ([`PlannedOutput`]);
//! - the **tiles** of the scratch store (cut from the south-west corner of the build region)
//!   and the **blocks** of the sweep: squares of tiles at most [`BLOCK_PX`] wide, swept row-major.
//!   A block is one tiled request, so colour stays f32 (requests up to 4096 pixels) and a block
//!   is the unit of parallel tiles (its tiles run as jobs of one scheduler);
//! - per node: **class** (locality), halo **padding factor**, whether it is **materialised**,
//!   its simulation resolution S and **refine levels**, and its **backend**, fixed for the whole
//!   build from static inputs (the snapshot's policy, kernels, cost model and the build's
//!   largest job; never the thread count);
//! - the **estimate** (time, memory, disk, workers; `estimate.rs`);
//! - the **build key**: blake3 of everything that changes the results (graph, world, seed,
//!   resolution, tile size, context resolution, region, resource revisions).

use crate::build::estimate::{
    Estimate, NodeTime, TILE_CACHE_BYTES, TimeInputs, scratch_bytes, time_formula,
};
use crate::build::export::{
    OUTPUT_TAG, OutFormat, OutLayout, OutPort, OutputLayer, OutputSettings, PlannedOutput,
    SPLAT_INPUT, mesh_coarsen_factor,
};
use crate::build::export_mesh::adaptive_mesh_file_bytes;
use crate::build::export_tempestarium::{file_bytes as tempestarium_file_bytes, is_tempestarium};
use crate::build::export_usd::{usd_scene_file_bytes, usd_scene_sources};
use crate::build::file_names::same_file;
use crate::build::profile::BuildProfile;
use crate::data::PortKind;
use crate::eval::backend::{BackendSnapshot, BackendTag, JobSize};
use crate::eval::cache::CacheKey;
use crate::eval::context::{CONTEXT_TILE_PX, ContextLayout, port_bytes};
use crate::eval::engine::{Engine, Plan, StepKind};
use crate::eval::exec::{StepUse, context_closure, job_bytes, plan_need, state_bytes};
use crate::eval::request::{EvalError, EvalOpts, ResourceTable};
use crate::eval::tiled::{WORLD_FIELD_MAX_RES, ports_read, tile_grid};
use crate::field::FieldKind;
use crate::gpu::types::{ComputePolicy, GpuSetup};
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::maskset::key_problem;
use crate::params::{ParamValue, Params};
use crate::region::Region;
use crate::registry::Registry;
use crate::spec::{Locality, NodeSpec, OutputSpec, Upsample};
use crate::world::WorldInfo;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;
use thiserror::Error;

/// Largest edge of one block of the sweep (the direct-request limit, plan 2.4).
pub const BLOCK_PX: u32 = crate::eval::request::DIRECT_MAX_PX;
/// The node type whose Key names one mask ([`wrong_mask_key`]).
const MASK_SPLIT: &str = "life.mask_split";
/// Ratio between refine levels (plan 2.5 point 5: S x 4, S x 16 ...).
pub const REFINE_RATIO: u32 = 4;
/// File bytes of one mesh vertex and one triangle in binary PLY (3 + 2 floats; 1 + 3 x 4 bytes).
pub const MESH_VERTEX_BYTES: u64 = 20;
pub const MESH_TRIANGLE_BYTES: u64 = 13;
/// Upper bounds of the same in OBJ text: a `v x y z` and a `vt u v` line of at most 28 bytes
/// each, and an `f a/a b/b c/c` line with indices of up to 8 digits (a 4096 x 4096 grid).
/// Measured on a 1024 x 1024 canyon with skirt: 133 bytes per vertex.
pub const OBJ_VERTEX_BYTES: u64 = 56;
pub const OBJ_TRIANGLE_BYTES: u64 = 56;

/// Errors of planning.
#[derive(Debug, Error, PartialEq)]
pub enum PlanError {
    #[error("{0}")]
    Profile(String),
    #[error("the graph has no Output node to build")]
    NoOutputs,
    #[error("Output {0:?} is not in the graph")]
    MissingOutput(NodeId),
    #[error("Output {node:?}: {msg}")]
    Output { node: NodeId, msg: String },
    /// A setting of a node, by the name on its card.
    #[error("{label}: {msg}")]
    Node {
        node: NodeId,
        label: String,
        msg: String,
    },
    #[error("planning failed: {0}")]
    Eval(String),
}

/// The locality class of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeClass {
    Pointwise,
    Halo,
    Pull,
    Global,
    Vector,
}

impl NodeClass {
    fn of(l: &Locality) -> Self {
        match l {
            Locality::Pointwise => NodeClass::Pointwise,
            Locality::Halo => NodeClass::Halo,
            Locality::Pull => NodeClass::Pull,
            Locality::Global { .. } => NodeClass::Global,
            Locality::Vector => NodeClass::Vector,
        }
    }
}

/// What the plan knows about one node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodePlan {
    pub type_id: String,
    pub label: String,
    pub class: NodeClass,
    /// Pixels a tile of this node computes per pixel of the tile (halo padding).
    pub padding: f64,
    /// Pixels computed once per build off the request grid: context passes (the inputs of
    /// `prepare` at S) and refine levels, the sum of all sizes.
    pub context_px: u64,
    pub materialised: bool,
    /// Simulation resolution S of a Global node (pixels across the world width).
    pub sim_res: Option<u32>,
    /// Pixels of the simulation grid (0 for a node without one).
    #[serde(default)]
    pub sim_px: u64,
    /// How many times the simulation runs: with other inputs (a simulation reads its inputs at
    /// twice its size) it runs again.
    #[serde(default)]
    pub sim_runs: u32,
    /// Refine levels between S and the build resolution (resolutions across the world).
    pub refine_levels: Vec<u32>,
    /// The backend of the node's tile phase for the whole build (`cpu` or `gpu/<kv>/<device>`).
    pub backend: String,
    pub ns_per_px: f64,
    pub mem_layers: u32,
    /// Channels of the node's widest field output.
    pub channels: u8,
    /// Channels of all field outputs. A step makes and keeps all of them.
    #[serde(default)]
    pub all_channels: u32,
    /// Maps of the mask set outputs ([`NodeSpec::mask_maps`] for each one).
    #[serde(default)]
    pub mask_maps: u32,
    /// Bytes of the results off the request grid (world fields that a simulation reads). The
    /// engine keeps them for the next tiles.
    #[serde(default)]
    pub world_field_bytes: u64,
}

/// One tile of the scratch store (indices relative to the build region, row 0 in the south).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildTile {
    pub tx: u32,
    pub ty: u32,
    pub region: Region,
}

/// One block of the sweep: tiles evaluated by one tiled request.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Indices into [`BuildPlan::tiles`].
    pub tiles: Vec<usize>,
    pub region: Region,
}

/// The adapter a build plans for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub adapter: String,
    pub driver: String,
    /// `GpuCaps::device_hash` (adapter and driver), hex.
    pub hash: String,
}

/// Everything a build needs besides the profile.
#[derive(Clone)]
pub struct BuildInput<'a> {
    pub engine: &'a Engine,
    pub graph: &'a GraphSnapshot,
    pub world: WorldInfo,
    pub resources: Arc<ResourceTable>,
    pub profile: &'a BuildProfile,
    /// Evaluation threads of the build (the number it really gets, plan 2.9).
    pub threads: u32,
    /// The GPU setup; `None` = CPU only.
    pub compute: Option<GpuSetup>,
    /// The memory budget of the build in bytes.
    pub budget: u64,
    /// Seed variant (0 for a single build).
    pub variant: u64,
}

/// The plan of a build.
#[derive(Clone)]
pub struct BuildPlan {
    pub profile: BuildProfile,
    pub region: Region,
    pub tile_px: u32,
    pub tiles: Vec<BuildTile>,
    pub blocks: Vec<Block>,
    /// One block that is not larger than one tile: answered by one direct request.
    pub direct: bool,
    pub outputs: Vec<PlannedOutput>,
    pub nodes: BTreeMap<NodeId, NodePlan>,
    pub policy: ComputePolicy,
    pub device: Option<DeviceInfo>,
    pub threads: u32,
    pub estimate: Estimate,
    pub notices: Vec<String>,
    /// blake3 of everything that changes the results, hex.
    pub key: String,
    /// The options of every request of the build.
    pub opts: EvalOpts,
    /// How the simulations and their inputs are made before the tiles (`None`: the first tile
    /// that reads them makes them).
    pub context: Option<Arc<ContextLayout>>,
    /// The region point sets are evaluated on (at most 8192 pixels per side).
    pub points_region: Region,
}

impl std::fmt::Debug for BuildPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildPlan")
            .field("region", &self.region)
            .field("tiles", &self.tiles.len())
            .field("blocks", &self.blocks.len())
            .field("direct", &self.direct)
            .field("outputs", &self.outputs.len())
            .field("key", &self.key)
            .finish()
    }
}

impl BuildPlan {
    /// Plan a build (pure; see the module documentation).
    pub fn new(input: &BuildInput<'_>) -> Result<Self, PlanError> {
        let p = input.profile;
        let problems = p.problems();
        if !problems.is_empty() {
            return Err(PlanError::Profile(problems.join(" ")));
        }
        let mut world = input.world.clone();
        world.seed = p.effective_seed(world.seed, input.variant);
        let region = build_region(&world, p)?;
        let tile_px = p.tile;
        let tiles = store_tiles(&region, tile_px);
        let blocks = blocks(&region, &tiles, tile_px, BLOCK_PX);
        let direct = blocks.len() == 1 && tiles.len() == 1;
        let largest = largest_job(&region, tile_px);
        let mut notices = Vec::new();
        let context_res = p.context_res.min(p.res);
        if context_res < p.context_res {
            notices.push(format!(
                "Simulations run at {context_res} pixels, the build resolution (the profile asks for {}).",
                p.context_res
            ));
        }
        let opts = EvalOpts {
            world: world.clone(),
            threads: Some(input.threads.max(1)),
            compute: input.compute.clone(),
            resources: input.resources.clone(),
            bypass_cache: p.bypass_cache,
            largest_job: Some(largest),
            ..EvalOpts::build(context_res)
        };
        let outputs = output_nodes(input)?;
        notices.extend(empty_output_notices(input.graph, &outputs));
        let points_region = points_region(&region, &outputs, &mut notices);
        let snap = Engine::snapshot(
            &opts,
            Region::on_grid(region.px, 0, 0, largest.w, largest.h),
        );
        let reference = reference_tile(&tiles);
        let view = TileView {
            reference,
            direct,
            ready: None,
        };
        // One small tile already is as large as all that its simulations read: the pass would only
        // make these fields a second time.
        let one_small_tile = tiles.len() == 1 && tile_px <= CONTEXT_TILE_PX;
        let has_tiles = outputs.iter().any(|o| !o.layers.is_empty());
        let context = (has_tiles && !direct && !opts.bypass_cache && !one_small_tile)
            .then(|| {
                let mut targets = Vec::new();
                for (o, l) in outputs
                    .iter()
                    .flat_map(|o| o.layers.iter().map(move |l| (o, l)))
                {
                    targets.extend(tiles.iter().map(|t| (l.target(o.node), t.region)));
                }
                let sets = set_targets(input.graph, &outputs).map(|(_, t)| (t, points_region));
                context_layout(input.engine, input.graph, &opts, targets, sets.collect())
            })
            .transpose()
            .map_err(|e| PlanError::Eval(e.to_string()))?
            .flatten();
        let ready = context.as_ref().map(ContextLayout::kept_keys);
        let view = TileView {
            ready: ready.as_ref(),
            ..view
        };
        let (nodes, mut marks, need) =
            plan_nodes(input, &outputs, &opts, &snap, view, &mut notices)?;
        wrong_mask_key(input.graph, &nodes)?;
        let device = device_info(input.compute.as_ref());
        let estimate = {
            let layout = context.as_ref();
            let tiles = (tiles.as_slice(), tile_px);
            estimate_build(input, &region, tiles, &outputs, &nodes, need, layout)
        };
        marks.climate = (nodes.values()).any(|n| CLIMATE_NODES.contains(&n.type_id.as_str()));
        marks.lake_deposits = nodes.values().any(|n| n.type_id == HYDRAULIC);
        marks.bicubic_import = (nodes.iter())
            .any(|(id, n)| n.type_id == IMPORT && reads_with_bicubic(input.graph, *id));
        let key = build_key(input, &world, &region, marks);
        Ok(Self {
            profile: p.clone(),
            region,
            tile_px,
            tiles,
            blocks,
            direct,
            outputs,
            nodes,
            policy: input
                .compute
                .as_ref()
                .map_or(ComputePolicy::CpuOnly, |s| s.policy),
            device,
            threads: input.threads.max(1),
            estimate,
            notices,
            key,
            opts,
            context: context.map(Arc::new),
            points_region,
        })
    }

    /// The same plan swept in smaller blocks (finer resume and cancel steps, less parallel
    /// tiles per request). `block_px` is capped at [`BLOCK_PX`].
    pub fn with_block_px(mut self, block_px: u32) -> Self {
        self.blocks = blocks(
            &self.region,
            &self.tiles,
            self.tile_px,
            block_px.min(BLOCK_PX),
        );
        self.direct = self.blocks.len() == 1 && self.tiles.len() == 1;
        self
    }

    /// The backend tag of every node, as written to the journal and the manifest.
    pub fn backends(&self) -> BTreeMap<NodeId, String> {
        self.nodes
            .iter()
            .map(|(id, n)| (*id, n.backend.clone()))
            .collect()
    }

    /// The raster layers of every output, in output order.
    pub fn layers(&self) -> impl Iterator<Item = (&PlannedOutput, &OutputLayer)> {
        self.outputs
            .iter()
            .flat_map(|o| o.layers.iter().map(move |l| (o, l)))
    }

    /// Every node upstream of `node` and the node itself.
    pub fn closure_of(graph: &GraphSnapshot, node: NodeId) -> BTreeSet<NodeId> {
        let mut s = graph.doc().upstream(node);
        s.insert(node);
        s
    }
}

/// A smaller form of a build that is too large for the memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmallerBuild {
    /// Pixels across the world width.
    pub res: u32,
    pub context_res: u32,
    /// [`Estimate::least_bytes`] of this form.
    pub least_bytes: u64,
}

/// The smallest context resolution that [`smaller_builds`] tries, and that the Build tab has.
const MIN_CONTEXT_RES: u32 = 512;
/// Image widths and context resolutions that [`smaller_builds`] tries.
const SMALLER_RES: [u32; 10] = [
    131_072, 65_536, 32_768, 16_384, 8192, 4096, 2048, 1024, 512, 256,
];

/// The forms of a build that need at most `room` bytes, each with the largest size that fits:
/// first a smaller image, then the same image with a smaller context resolution. Each form is
/// planned in full. Empty when nothing fits.
pub fn smaller_builds(input: &BuildInput<'_>, room: u64) -> Vec<SmallerBuild> {
    let (res, context) = (input.profile.res, input.profile.context_res);
    let try_form = |res: u32, context_res: u32| {
        let profile = BuildProfile {
            res,
            context_res,
            ..input.profile.clone()
        };
        let plan = BuildPlan::new(&BuildInput {
            profile: &profile,
            ..input.clone()
        });
        let e = plan.ok()?.estimate;
        let least_bytes = e.least_bytes;
        (e.needed_bytes() <= room).then_some(SmallerBuild {
            res,
            context_res,
            least_bytes,
        })
    };
    let below = |top: u32| SMALLER_RES.into_iter().filter(move |r| *r < top);
    let image = below(res).find_map(|r| try_form(r, context));
    let simulation = below(context.min(res))
        .filter(|c| *c >= MIN_CONTEXT_RES)
        .find_map(|c| try_form(res, c));
    image.into_iter().chain(simulation).collect()
}

/// The region of a build: the whole world at `res`, or the profile region snapped to that grid.
pub fn build_region(world: &WorldInfo, p: &BuildProfile) -> Result<Region, PlanError> {
    let whole = world.grid_region(p.res);
    let Some(rect) = p.region else {
        return Ok(whole);
    };
    let px = whole.px;
    let x0 = (rect.min.x / px).floor() as i64;
    let y0 = (rect.min.y / px).floor() as i64;
    let x1 = (rect.max.x / px).ceil() as i64;
    let y1 = (rect.max.y / px).ceil() as i64;
    let r = Region::on_grid(px, x0, y0, (x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32);
    r.intersect(&whole)
        .ok_or_else(|| PlanError::Profile("The build region lies outside the world.".into()))
}

/// The tiles of the scratch store, cut from the south-west corner, row-major from the south.
pub fn store_tiles(region: &Region, tile_px: u32) -> Vec<BuildTile> {
    let t = tile_px.max(1);
    let [ix, iy] = region.world_px();
    let mut v = Vec::new();
    for ty in 0..region.h.div_ceil(t) {
        for tx in 0..region.w.div_ceil(t) {
            let w = t.min(region.w - tx * t);
            let h = t.min(region.h - ty * t);
            let r = Region::on_grid(
                region.px,
                ix + i64::from(tx * t),
                iy + i64::from(ty * t),
                w,
                h,
            );
            v.push(BuildTile { tx, ty, region: r });
        }
    }
    v
}

/// Squares of tiles at most `block_px` wide (at least one tile), row-major from the south.
pub fn blocks(region: &Region, tiles: &[BuildTile], tile_px: u32, block_px: u32) -> Vec<Block> {
    let side = (block_px / tile_px.max(1)).max(1);
    let cols = region.w.div_ceil(tile_px.max(1));
    let rows = region.h.div_ceil(tile_px.max(1));
    let mut v = Vec::new();
    for by in 0..rows.div_ceil(side) {
        for bx in 0..cols.div_ceil(side) {
            let idx: Vec<usize> = tiles
                .iter()
                .enumerate()
                .filter(|(_, t)| t.tx / side == bx && t.ty / side == by)
                .map(|(i, _)| i)
                .collect();
            let region = union(idx.iter().map(|&i| tiles[i].region));
            if let Some(region) = region {
                v.push(Block { tiles: idx, region });
            }
        }
    }
    v
}

/// The union (bounding region) of regions on one grid.
pub fn union(mut rs: impl Iterator<Item = Region>) -> Option<Region> {
    let first = rs.next()?;
    Some(rs.fold(first, |a, b| a.union(&b)))
}

/// The largest job of the build (one tile): the backend choice uses it (plan 2.10).
fn largest_job(region: &Region, tile_px: u32) -> JobSize {
    JobSize::new(region.w.min(tile_px), region.h.min(tile_px))
}

/// The tile the planner looks at: the middle one (interior tiles carry the full halo).
fn reference_tile(tiles: &[BuildTile]) -> Region {
    tiles[tiles.len() / 2].region
}

/// The Output nodes of the build with their settings and layers.
fn output_nodes(input: &BuildInput<'_>) -> Result<Vec<PlannedOutput>, PlanError> {
    let doc = input.graph.doc();
    let reg = input.engine.registry();
    let wanted: Vec<NodeId> = if input.profile.outputs.is_empty() {
        doc.nodes
            .iter()
            .filter(|(_, n)| {
                reg.spec(&n.type_id)
                    .is_some_and(|s| s.tags.contains(&OUTPUT_TAG))
                    && !n.bypass
            })
            .map(|(id, _)| *id)
            .collect()
    } else {
        input.profile.outputs.clone()
    };
    if wanted.is_empty() {
        return Err(PlanError::NoOutputs);
    }
    let outputs = wanted
        .into_iter()
        .map(|id| planned_output(input, id))
        .collect::<Result<Vec<_>, _>>()?;
    one_tempestarium_output(&outputs)?;
    let region = build_region(&input.world, input.profile)?;
    if let Some((node, file)) = same_file(&outputs, &region) {
        return Err(PlanError::Output {
            node,
            msg: format!("Two Outputs write the file {file}. Give each Output its own Name."),
        });
    }
    Ok(outputs)
}

/// Refuses a Mask Set Split with a Key that no mask can have. In the preview this is a notice and an
/// empty mask, because a person can be typing. The files of a build would be wrong.
fn wrong_mask_key(
    graph: &GraphSnapshot,
    nodes: &BTreeMap<NodeId, NodePlan>,
) -> Result<(), PlanError> {
    for (id, plan) in nodes.iter().filter(|(_, n)| n.type_id == MASK_SPLIT) {
        let doc = graph.node(*id).filter(|n| !n.bypass);
        let Some(ParamValue::Text(key)) = doc.and_then(|n| n.params.get("key")) else {
            continue;
        };
        let key = key.trim();
        if let Some(msg) = key_problem(key).filter(|_| !key.is_empty()) {
            return Err(PlanError::Node {
                node: *id,
                label: plan.label.clone(),
                msg,
            });
        }
    }
    Ok(())
}

/// The Tempestarium files have fixed names (plan 5.1), so a build writes at most one.
fn one_tempestarium_output(outputs: &[PlannedOutput]) -> Result<(), PlanError> {
    match outputs.iter().filter(|o| is_tempestarium(o)).nth(1) {
        Some(second) => Err(PlanError::Output {
            node: second.node,
            msg: "a build writes one Tempestarium output (its file names are fixed)".into(),
        }),
        None => Ok(()),
    }
}

fn planned_output(input: &BuildInput<'_>, id: NodeId) -> Result<PlannedOutput, PlanError> {
    let doc = input.graph.node(id).ok_or(PlanError::MissingOutput(id))?;
    let spec = input
        .engine
        .registry()
        .spec(&doc.type_id)
        .filter(|s| s.tags.contains(&OUTPUT_TAG))
        .ok_or_else(|| PlanError::Output {
            node: id,
            msg: format!("`{}` is not an Output node", doc.type_id),
        })?;
    let params = Params::normalize(spec.params, &doc.params).map_err(|e| PlanError::Output {
        node: id,
        msg: e.to_string(),
    })?;
    let settings =
        OutputSettings::from_params(&params).map_err(|msg| PlanError::Output { node: id, msg })?;
    let mut layers = Vec::new();
    if settings.layout == OutLayout::Splat {
        let sources = input.graph.input_slots(id, SPLAT_INPUT);
        layers.extend(
            sources
                .into_iter()
                .map(|(slot, src)| OutputLayer::splat(id, slot, src.clone())),
        );
    } else if let Some(kind) = settings.port.field_kind() {
        layers.push(OutputLayer::new(id, settings.port.id(), kind));
        let mask_connected = !input.graph.inputs(id, "mask").is_empty();
        if settings.is_mesh() && settings.port != OutPort::Mask && mask_connected {
            layers.push(OutputLayer::new(id, "mask", FieldKind::Mask));
        }
        let color_connected = !input.graph.inputs(id, "color").is_empty();
        if matches!(
            settings.layout,
            OutLayout::AdaptiveMesh | OutLayout::UsdScene
        ) && settings.port != OutPort::Color
            && color_connected
        {
            layers.push(OutputLayer::new(id, "color", FieldKind::Color));
        }
    }
    let planned = PlannedOutput {
        node: id,
        label: doc.label.clone().unwrap_or_else(|| spec.label.to_string()),
        settings,
        layers,
    };
    // Refused before the sweep, not after hours of evaluation.
    let region = build_region(&input.world, input.profile)?;
    let problem = planned
        .unavailable()
        .or_else(|| planned.settings_problem(&region));
    match problem {
        Some(msg) => Err(PlanError::Output { node: id, msg }),
        None => Ok(planned),
    }
}

/// The Outputs that write an input without a wire: their files are empty. The Output node gives
/// the same sentences in the graph, but a build does not show the notices of that node.
fn empty_output_notices(graph: &GraphSnapshot, outputs: &[PlannedOutput]) -> Vec<String> {
    const PORTS: [OutPort; 4] = [
        OutPort::Height,
        OutPort::Mask,
        OutPort::Color,
        OutPort::Points,
    ];
    let mut notices = Vec::new();
    for out in outputs {
        // The splat layout reads Layers, and the plan refuses it without a wire there.
        if out.settings.layout == OutLayout::Splat {
            continue;
        }
        let has_wire = |port: OutPort| !graph.inputs(out.node, port.id()).is_empty();
        let port = out.settings.port;
        if has_wire(port) {
            continue;
        }
        let mut notice = format!(
            "Output writes {} but nothing is connected there.",
            port.label()
        );
        if let Some(wired) = PORTS.into_iter().find(|p| has_wire(*p)) {
            notice.push_str(&format!(
                " Below Write in the inspector, click {}.",
                wired.label()
            ));
        }
        if !notices.contains(&notice) {
            notices.push(notice);
        }
    }
    notices
}

/// Point sets are evaluated once on the build region, coarsened to at most 8192 pixels per
/// side (like the Pull fallback of plan 2.5 point 3).
fn points_region(region: &Region, outputs: &[PlannedOutput], notices: &mut Vec<String>) -> Region {
    let side = region.w.max(region.h);
    let factor = side.div_ceil(WORLD_FIELD_MAX_RES).max(1);
    if factor > 1 && outputs.iter().any(PlannedOutput::is_points) {
        notices.push(format!(
            "Point outputs are computed at {} pixels across (the build is {}).",
            region.w.div_ceil(factor),
            region.w
        ));
    }
    if factor > 1 {
        region.coarsen(factor)
    } else {
        *region
    }
}

/// The point sets and paths that the export phase evaluates, each with its Output node.
pub(crate) fn set_targets<'a>(
    graph: &'a GraphSnapshot,
    outputs: &'a [PlannedOutput],
) -> impl Iterator<Item = (NodeId, PortRef)> + 'a {
    outputs.iter().flat_map(move |o| {
        let points = o.is_points().then(|| PortRef::new(o.node, "points"));
        let all = points.into_iter().chain(usd_scene_sources(graph, o));
        all.map(|t| (o.node, t)).collect::<Vec<_>>()
    })
}

/// The context pass of a build for its `tiles` and for the point sets and paths of its export.
/// When these do not allow the pass, it is only for the tiles.
pub(crate) fn context_layout(
    engine: &Engine,
    graph: &GraphSnapshot,
    opts: &EvalOpts,
    mut tiles: Vec<(PortRef, Region)>,
    sets: Vec<(PortRef, Region)>,
) -> Result<Option<ContextLayout>, EvalError> {
    let new = |targets: &[_]| ContextLayout::new(engine, graph, opts, targets, CONTEXT_TILE_PX);
    if !sets.is_empty() {
        let n = tiles.len();
        tiles.extend(sets);
        if let Ok(Some(l)) = new(&tiles) {
            return Ok(Some(l));
        }
        tiles.truncate(n);
    }
    new(&tiles)
}

/// The tile that stands for all tiles of a build.
#[derive(Clone, Copy)]
struct TileView<'a> {
    /// The results that are there before the first tile ([`ContextLayout::kept_keys`]).
    ready: Option<&'a HashSet<CacheKey>>,
    reference: Region,
    /// One direct request gives the whole build ([`BuildPlan::direct`]).
    direct: bool,
}

/// The memory that the requests of a build must have, whatever the budget is.
#[derive(Clone, Debug, Default, PartialEq)]
struct BuildNeed {
    /// One request with everything that its simulations read.
    request: u64,
    /// The node that runs when `request` is reached.
    node: Option<NodeId>,
    /// One tile with what it reads from other tiles, when the results of the simulations are
    /// there.
    tile: u64,
    /// The node that runs when `tile` is reached.
    tile_node: Option<NodeId>,
    /// Outputs and work of the largest single job.
    largest_job: u64,
    /// Pixels that one tile of a node computes for each pixel of the tile.
    padding: BTreeMap<NodeId, f64>,
}

impl BuildNeed {
    /// Counts the plan of one tile of `node`. `stored` has the nodes whose tiles the request
    /// keeps, so a tile of another node reads them and does not make them again.
    fn add(
        &mut self,
        reg: &Registry,
        plan: &Plan,
        stored: &BTreeSet<NodeId>,
        ready: Option<&HashSet<CacheKey>>,
    ) {
        let there = |i: usize| ready.is_some_and(|k| k.contains(&plan.steps[i].key));
        let simulated = context_closure(plan);
        let own = plan.steps[plan.target].node;
        let mut uses = vec![StepUse::Skip; plan.steps.len()];
        let mut open = vec![plan.target];
        while let Some(i) = open.pop() {
            if uses[i] != StepUse::Skip {
                continue;
            }
            let s = &plan.steps[i];
            if there(i) {
                uses[i] = StepUse::Held;
                continue;
            }
            let read = s.node != own
                && stored.contains(&s.node)
                && s.region.same_grid(&plan.region)
                && !simulated.contains(&i);
            uses[i] = if read { StepUse::Held } else { StepUse::Run };
            if !read {
                open.extend(s.deps());
            }
        }
        // The tiles that it reads are all there before its first step runs.
        let mut tiles = 0;
        for (i, s) in plan.steps.iter().enumerate() {
            if uses[i] != StepUse::Held || there(i) {
                continue;
            }
            let mut ports = BTreeSet::new();
            for (c, _) in uses.iter().enumerate().filter(|(_, u)| **u == StepUse::Run) {
                ports_read(plan, c, i, &mut ports);
            }
            tiles += port_bytes(reg.spec(&s.type_id), &s.region, &ports);
        }
        let tile_px = plan.region.pixel_count().max(1) as f64;
        for (s, u) in plan.steps.iter().zip(&uses) {
            let tiled = s.kind == StepKind::Eval && s.region.same_grid(&plan.region);
            if *u == StepUse::Run && tiled {
                let pad = self.padding.entry(s.node).or_default();
                *pad = pad.max(s.region.pixel_count() as f64 / tile_px);
            }
        }
        let all = plan_need(reg, plan, &uses);
        if all.bytes + tiles > self.request {
            self.request = all.bytes + tiles;
            self.node = all.step.map(|i| plan.steps[i].node);
        }
        self.largest_job = self.largest_job.max(all.largest_job);
        for i in simulated {
            uses[i] = StepUse::Skip;
        }
        let tile = plan_need(reg, plan, &uses);
        if tile.bytes + tiles > self.tile {
            self.tile = tile.bytes + tiles;
            self.tile_node = tile.step.map(|i| plan.steps[i].node);
        }
    }
}

/// Collects node facts from the plans of one reference tile per raster layer (and the points
/// region for point outputs). The second value says what the nodes enlarge ([`enlarges`]).
fn plan_nodes(
    input: &BuildInput<'_>,
    outputs: &[PlannedOutput],
    opts: &EvalOpts,
    snap: &BackendSnapshot,
    view: TileView<'_>,
    notices: &mut Vec<String>,
) -> Result<(BTreeMap<NodeId, NodePlan>, KeyMarks, BuildNeed), PlanError> {
    let reference = view.reference;
    let reg = input.engine.registry();
    let mut nodes = BTreeMap::new();
    let mut marks = KeyMarks::default();
    let mut seen_steps = BTreeSet::new();
    let mut seen_notices = BTreeSet::new();
    let mut plans = Vec::new();
    for out in outputs {
        let targets: Vec<(PortRef, Region)> = if out.is_points() {
            vec![(PortRef::new(out.node, "points"), reference)]
        } else {
            out.layers
                .iter()
                .map(|l| (l.target(out.node), reference))
                .chain(
                    usd_scene_sources(input.graph, out)
                        .into_iter()
                        .map(|t| (t, reference)),
                )
                .collect()
        };
        for (target, r) in targets {
            let plan = input
                .engine
                .plan_with(input.graph, &target, r, opts, snap)
                .map_err(|e| PlanError::Eval(e.to_string()))?;
            for n in &plan.notices {
                if seen_notices.insert(n.clone()) {
                    notices.push(n.clone());
                }
            }
            marks.enlarges_mask |= enlarges(input, &plan, |o| {
                matches!(o.kind, PortKind::Mask | PortKind::Masks)
            });
            marks.enlarges_from_zero |=
                enlarges(input, &plan, |o| o.upsample == Upsample::SmoothFromZero);
            merge_plan(input, &plan, &reference, &mut nodes);
            add_world_fields(input, &plan, &reference, &mut nodes, &mut seen_steps);
            plans.push(plan);
        }
    }
    mark_materialised(input, outputs, &mut nodes);
    plans.extend(plans_of_tiles(input, opts, snap, reference, &nodes));
    let stored: BTreeSet<NodeId> = nodes
        .iter()
        .filter(|(_, n)| !view.direct && n.materialised && n.class != NodeClass::Vector)
        .map(|(id, _)| *id)
        .collect();
    let mut need = BuildNeed::default();
    for plan in &plans {
        add_world_fields(input, plan, &reference, &mut nodes, &mut seen_steps);
        need.add(reg, plan, &stored, view.ready);
    }
    for (id, pad) in &need.padding {
        if let Some(n) = nodes.get_mut(id) {
            n.padding = *pad;
        }
    }
    Ok((nodes, marks, need))
}

/// True when a step of the plan brings an output that `which` names from larger to smaller
/// pixels: a node with a resolution of its own, or a node whose halo is too wide for the build
/// resolution. A refine
/// level of a Global node does not count: it can read the enlarged height of the level below, but
/// no node of the package reads a mask of it, so its result is the one of version 1.1.2.
fn enlarges(input: &BuildInput<'_>, plan: &Plan, which: fn(&OutputSpec) -> bool) -> bool {
    let reg = input.engine.registry();
    plan.steps.iter().any(|step| {
        let StepKind::Resample { source, .. } = &step.kind else {
            return false;
        };
        let enlarges = (plan.steps.get(*source)).is_some_and(|s| s.region.px > step.region.px);
        enlarges && (reg.spec(&step.type_id)).is_some_and(|spec| spec.outputs.iter().any(which))
    })
}

/// Adds the work off the request grid of a plan, and the results of it that the engine keeps.
/// `seen` holds the steps of the plans before: two outputs share the results of a step.
fn add_world_fields(
    input: &BuildInput<'_>,
    plan: &Plan,
    reference: &Region,
    nodes: &mut BTreeMap<NodeId, NodePlan>,
    seen: &mut BTreeSet<CacheKey>,
) {
    let reg = input.engine.registry();
    for step in &plan.steps {
        let simulation = step.kind == StepKind::Prepare;
        if (step.region.same_grid(reference) && !simulation) || !seen.insert(step.key) {
            continue;
        }
        let Some(n) = nodes.get_mut(&step.node) else {
            continue;
        };
        match step.kind {
            StepKind::Prepare => n.sim_runs += 1,
            StepKind::Eval => n.context_px += step.region.pixel_count(),
            _ => {}
        }
        if step.store && !step.region.same_grid(reference) {
            let spec = reg.spec(&step.type_id);
            n.world_field_bytes += job_bytes(spec, step).output + state_bytes(spec, step);
        }
    }
}

/// The tiles of a materialised node are planned by themselves, and each of these plans reads
/// world fields of its own size.
fn plans_of_tiles(
    input: &BuildInput<'_>,
    opts: &EvalOpts,
    snap: &BackendSnapshot,
    reference: Region,
    nodes: &BTreeMap<NodeId, NodePlan>,
) -> Vec<Plan> {
    let doc = input.graph.doc();
    let ports: BTreeSet<PortRef> = nodes
        .iter()
        .filter(|(_, n)| n.materialised)
        .flat_map(|(id, _)| doc.outgoing(*id))
        .map(|e| e.from.clone())
        .collect();
    // An estimate only: a real problem of the node was found in the plans of the outputs.
    (ports.iter())
        .filter_map(|port| {
            let plan = (input.engine).plan_with(input.graph, port, reference, opts, snap);
            plan.ok()
        })
        .collect()
}

/// Adds the steps of one reference plan to the node table.
fn merge_plan(
    input: &BuildInput<'_>,
    plan: &Plan,
    reference: &Region,
    nodes: &mut BTreeMap<NodeId, NodePlan>,
) {
    let reg = input.engine.registry();
    let tile_px = reference.pixel_count().max(1) as f64;
    for step in &plan.steps {
        let Some(spec) = reg.spec(&step.type_id) else {
            continue;
        };
        let entry = nodes
            .entry(step.node)
            .or_insert_with(|| new_node_plan(input, step.node, spec));
        match step.kind {
            StepKind::Prepare => {
                let s = step.region.w;
                entry.sim_res = Some(s);
                entry.sim_px = step.region.pixel_count();
                // S and the profile both count pixels across the world width, also for a region
                // build and for a world that is deeper than wide.
                entry.refine_levels = refine_levels(s, input.profile.res);
            }
            StepKind::Eval if step.region.same_grid(reference) => {
                let pad = step.region.pixel_count() as f64 / tile_px;
                entry.padding = entry.padding.max(pad);
                entry.backend = step.backend.tag.to_string();
            }
            _ => {}
        }
    }
    for n in nodes.values_mut() {
        if n.backend.is_empty() {
            n.backend = BackendTag::Cpu.to_string();
        }
    }
}

fn new_node_plan(input: &BuildInput<'_>, id: NodeId, spec: &NodeSpec) -> NodePlan {
    let label = input
        .graph
        .node(id)
        .and_then(|n| n.label.clone())
        .unwrap_or_else(|| spec.label.to_string());
    NodePlan {
        type_id: spec.type_id.to_string(),
        label,
        class: NodeClass::of(&spec.locality),
        padding: 0.0,
        context_px: 0,
        materialised: false,
        sim_res: None,
        sim_px: 0,
        sim_runs: 0,
        refine_levels: Vec::new(),
        backend: String::new(),
        ns_per_px: f64::from(spec.cost.ns_per_px),
        mem_layers: u32::from(spec.cost.mem_layers),
        channels: spec
            .outputs
            .iter()
            .filter_map(|o| o.kind.field_kind())
            .map(|k| k.channels())
            .max()
            .unwrap_or(1),
        all_channels: spec
            .outputs
            .iter()
            .filter_map(|o| o.kind.field_kind())
            .map(|k| u32::from(k.channels()))
            .sum(),
        mask_maps: spec.all_mask_maps(),
        world_field_bytes: 0,
    }
}

/// Share of the world grid that a build region covers (1 for a whole-world build). A refine
/// level is computed only over the part of the world the build asks for.
fn region_share(input: &BuildInput<'_>, region: &Region) -> f64 {
    let whole = input
        .world
        .grid_region(input.profile.res)
        .pixel_count()
        .max(1);
    (region.pixel_count() as f64 / whole as f64).min(1.0)
}

/// Bytes of the refine levels of the nodes for a build covering `share` of `world`.
fn refine_bytes(nodes: &BTreeMap<NodeId, NodePlan>, world: &WorldInfo, share: f64) -> u64 {
    nodes
        .values()
        .flat_map(|n| n.refine_levels.iter().map(move |&l| (l, n.channels)))
        .map(|(l, c)| {
            let world_bytes = world.grid_region(l).pixel_count() * 4 * u64::from(c);
            (world_bytes as f64 * share).ceil() as u64
        })
        .sum()
}

/// Refine levels S x 4, S x 16 ... below the request resolution `r` (plan 2.5 point 5).
pub fn refine_levels(s: u32, r: u32) -> Vec<u32> {
    let mut v = Vec::new();
    let mut level = u64::from(s) * u64::from(REFINE_RATIO);
    while level < u64::from(r) {
        v.push(level as u32);
        level *= u64::from(REFINE_RATIO);
    }
    v
}

/// Plan 2.5 point 2: materialised when a consumer is Halo, Pull or Global, or more than one
/// consumer, or a refine level, or a build output.
fn mark_materialised(
    input: &BuildInput<'_>,
    outputs: &[PlannedOutput],
    nodes: &mut BTreeMap<NodeId, NodePlan>,
) {
    let doc = input.graph.doc();
    let classes: BTreeMap<NodeId, NodeClass> = nodes.iter().map(|(k, v)| (*k, v.class)).collect();
    let out_ids: BTreeSet<NodeId> = outputs.iter().map(|o| o.node).collect();
    for (id, n) in nodes.iter_mut() {
        let consumers: BTreeSet<NodeId> = doc
            .outgoing(*id)
            .iter()
            .map(|e| e.to.node)
            .filter(|c| classes.contains_key(c))
            .collect();
        let wide_consumer = consumers.iter().any(|c| {
            matches!(
                classes.get(c),
                Some(NodeClass::Halo | NodeClass::Pull | NodeClass::Global)
            )
        });
        n.materialised = wide_consumer
            || consumers.len() > 1
            || !n.refine_levels.is_empty()
            || out_ids.contains(id);
    }
}

/// The adapter of the GPU setup.
fn device_info(compute: Option<&GpuSetup>) -> Option<DeviceInfo> {
    let caps = compute?.executor.caps();
    Some(DeviceInfo {
        adapter: caps.adapter_name.clone(),
        driver: format!("{} {}", caps.driver, caps.driver_info)
            .trim()
            .to_string(),
        hash: format!("{:016x}", caps.device_hash()),
    })
}

/// Tiles that wait for other tiles: at least so much stays in memory.
const MIN_KEPT_BYTES: u64 = 128 << 20;
/// A waiting tile goes with its last reader and is packed on the disk, so only a part of all
/// waiting bytes is there at one time: 22 to 29 % measured. The plan asks for one half.
const SPILL_PART: u64 = 2;
/// The process itself, and small memory inside the nodes that no spec says.
pub const PROCESS_BYTES: u64 = 256 << 20;

/// The estimate of plan 2.5 (time, disk) and 2.9 (memory, workers).
fn estimate_build(
    input: &BuildInput<'_>,
    region: &Region,
    (tiles, tile_px): (&[BuildTile], u32),
    outputs: &[PlannedOutput],
    nodes: &BTreeMap<NodeId, NodePlan>,
    need: BuildNeed,
    context: Option<&ContextLayout>,
) -> Estimate {
    let px = region.pixel_count();
    // The largest tile: a build that is smaller than a tile has no full one.
    let tile_area = tiles
        .iter()
        .map(|t| t.region.pixel_count())
        .max()
        .unwrap_or(0);
    let node_times: Vec<NodeTime> = nodes
        .values()
        .map(|n| node_time(input, n, px, tiles.len() as u64, tile_area))
        .collect();
    let gpu_calibrated = nodes
        .values()
        .zip(&node_times)
        .all(|(n, t)| !n.backend.starts_with("gpu") || t.gpu_seconds.is_some());
    let scratch: u64 = outputs
        .iter()
        .flat_map(|o| o.layers.iter())
        .map(|l| scratch_bytes(px, u64::from(l.kind.channels()), tiles.len() as u64))
        .sum();
    let (seconds, cpu_seconds, gpu_seconds, disk_seconds) = time_formula(&TimeInputs {
        nodes: node_times,
        threads: input.threads,
        scratch_bytes: scratch,
    });
    let block_side = u64::from((BLOCK_PX / tile_px.max(1)).max(1));
    let block_px = (block_side * block_side * tile_area).min(px);
    let direct = tiles.len() == 1;
    let live_scratch: u64 = nodes
        .values()
        .filter(|n| n.materialised)
        .map(|n| block_px * 4 * u64::from(n.channels))
        .sum();
    let refine = refine_bytes(nodes, &input.world, region_share(input, region));
    let budget = input.profile.mem_budget.unwrap_or(input.budget);
    let tile_cache = tile_cache_bytes(budget);
    let stored = tile_cache.min(scratch);
    let pass = |n: u32| {
        let need = context.map(|c| c.need(input.engine.registry(), n));
        need.unwrap_or_default()
    };
    let one = pass(1);
    // Without the pass, the states of the simulations stay while the cache has room.
    let simulated: u64 = nodes
        .values()
        .map(|n| n.sim_px * 4 * (u64::from(n.mem_layers) + u64::from(n.channels)))
        .sum();
    let prepare = if context.is_some() {
        one.stays
    } else {
        simulated
    };
    let request = if context.is_some() { 0 } else { need.request };
    let working = |n: u32| {
        let tiles = u64::from(n).saturating_mul(need.tile);
        (pass(n).peak).max(request).max(one.stays + tiles)
    };
    // Tiles that wait for other tiles. Some stay in memory, the others go to the disk.
    let waiting = if direct {
        0
    } else {
        one.kept.max(live_scratch)
    };
    let least_kept = waiting.min(MIN_KEPT_BYTES);
    let channels = outputs.iter().flat_map(|o| &o.layers);
    let channels = channels.map(|l| u64::from(l.kind.channels())).max();
    // The tiles of a request lie on the grid of the world. In a region build that does not begin
    // there, the driver puts a whole block together and cuts the tiles of the store from it.
    let grid = tile_grid(region, tile_px);
    let same = |t: &BuildTile| grid.iter().any(|g| g.region == t.region);
    let copied = if !direct && tiles.iter().all(same) {
        tile_area
    } else {
        block_px
    };
    let copies = 2 * copied * 4 * channels.unwrap_or(0);
    let fixed = stored + copies + PROCESS_BYTES;
    let fits = |n: &u32| fixed + working(*n) + least_kept <= budget;
    let workers = (2..=input.threads.max(1)).rev().find(fits).unwrap_or(1);
    let engine = working(1) + least_kept;
    // The steps of one tile run side by side while there is room, so they get a part of it.
    let room = budget.saturating_sub(fixed + working(workers) + least_kept);
    let keep = (least_kept + room / 2).min(waiting);
    let node = if one.peak > request.max(one.stays + need.tile) {
        one.node
    } else if request > one.stays + need.tile {
        need.node
    } else {
        need.tile_node
    };
    Estimate {
        seconds,
        cpu_seconds,
        gpu_seconds,
        disk_seconds,
        gpu_calibrated,
        threads: input.threads.max(1),
        output_bytes: outputs.iter().map(|o| output_file_bytes(o, region)).sum(),
        scratch_bytes: scratch,
        refine_bytes: refine,
        live_scratch_bytes: live_scratch,
        prepare_bytes: prepare,
        peak_worker_bytes: need.tile,
        budget,
        tile_cache_bytes: tile_cache,
        workers,
        peak_bytes: peak_bytes(
            budget,
            fixed + working(workers) + keep,
            kept_bytes(nodes, px) + stored + prepare + need.tile,
        ),
        least_bytes: fixed + engine,
        largest_job_bytes: need.largest_job.max(one.largest_job),
        engine_bytes: engine,
        keep_bytes: keep,
        spill_bytes: (waiting - keep) / SPILL_PART,
        copy_bytes: copies,
        largest_node: node
            .and_then(|id| nodes.get(&id))
            .map(|n| n.label.clone())
            .unwrap_or_default(),
    }
}

/// The RAM cache of the scratch store: 2 GiB, at most an eighth of the budget.
pub fn tile_cache_bytes(budget: u64) -> u64 {
    TILE_CACHE_BYTES.min(budget / 8)
}

/// Bytes of all results of a build. The engine keeps them while its budget has room, so that
/// no step runs two times.
fn kept_bytes(nodes: &BTreeMap<NodeId, NodePlan>, px: u64) -> u64 {
    nodes
        .values()
        .map(|n| {
            let padded = (px as f64 * n.padding.max(1.0)) as u64;
            padded * 4 * u64::from(n.all_channels + n.mask_maps) + n.world_field_bytes
        })
        .sum()
}

/// The peak of a build: what it `needs`, or more when it can keep results (`with_kept`), but
/// then not more than the budget.
fn peak_bytes(budget: u64, needs: u64, with_kept: u64) -> u64 {
    needs.max(with_kept.min(budget))
}

fn node_time(
    input: &BuildInput<'_>,
    n: &NodePlan,
    px: u64,
    tiles: u64,
    tile_area: u64,
) -> NodeTime {
    const NS: f64 = 1e-9;
    let tile_phase = n.ns_per_px * px as f64 * n.padding.max(1.0) * NS;
    let prepare = n.ns_per_px * (n.sim_px * u64::from(n.sim_runs)) as f64 * NS;
    let context = n.ns_per_px * n.context_px as f64 * NS;
    let gpu_seconds = n
        .backend
        .starts_with("gpu")
        .then(|| gpu_tile_ns(input, n, tile_area))
        .flatten()
        .map(|ns| ns * tiles as f64 * NS);
    NodeTime {
        cpu_seconds: tile_phase + prepare + context,
        gpu_seconds,
    }
}

/// GPU nanoseconds of one tile of a node from the calibration (`None` without one).
fn gpu_tile_ns(input: &BuildInput<'_>, n: &NodePlan, tile_area: u64) -> Option<f64> {
    let setup = input.compute.as_ref()?;
    let k = setup.kernels.lookup(&n.type_id)?;
    let padded = (tile_area as f64 * n.padding.max(1.0)) as u64;
    let up = padded * 4;
    let down = tile_area * 4 * u64::from(n.channels);
    setup.cost.gpu_ns(k.spec(), padded, up, down)
}

/// File bytes of one output (uncompressed upper bound; 0 for points, whose count is unknown).
fn output_file_bytes(o: &PlannedOutput, region: &Region) -> u64 {
    if o.is_points() {
        return 0;
    }
    if o.settings.layout == OutLayout::AdaptiveMesh {
        let textured = o.layers.iter().any(|l| l.kind == FieldKind::Color);
        return adaptive_mesh_file_bytes(&o.settings, region, textured);
    }
    if is_tempestarium(o) {
        return tempestarium_file_bytes();
    }
    if o.settings.layout == OutLayout::UsdScene {
        let textured = o.layers.iter().any(|l| l.kind == FieldKind::Color);
        return usd_scene_file_bytes(&o.settings, region, textured);
    }
    if o.settings.is_mesh() {
        let vertices = region.coarsen(mesh_coarsen_factor(region)).pixel_count();
        return vertices * mesh_bytes_per_vertex(o.settings.format);
    }
    region.pixel_count() * o.file_bytes_per_px()
}

/// File bytes per grid vertex of a grid mesh (one vertex and two triangles).
fn mesh_bytes_per_vertex(format: OutFormat) -> u64 {
    match format {
        OutFormat::Obj => OBJ_VERTEX_BYTES + 2 * OBJ_TRIANGLE_BYTES,
        _ => MESH_VERTEX_BYTES + 2 * MESH_TRIANGLE_BYTES,
    }
}

/// True when an input that takes many wires has an empty slot below a wired one.
fn has_empty_slot(input: &BuildInput<'_>) -> bool {
    let doc = input.graph.doc();
    doc.nodes.iter().any(|(id, n)| {
        let spec = input.engine.registry().spec(&n.type_id);
        spec.into_iter()
            .flat_map(|s| s.inputs)
            .filter(|i| i.variadic)
            .any(|i| {
                let slots = input.graph.input_slots(*id, i.id);
                slots.iter().zip(0u32..).any(|((slot, _), k)| *slot != k)
            })
    })
}

/// The nodes that run the climate model.
const CLIMATE_NODES: [&str; 2] = ["climate.climate", "climate.weather_state"];

/// The node that lets sediment settle in lakes.
const HYDRAULIC: &str = "erosion.hydraulic_erosion";

/// The node that reads an image or a mesh, and its Filter ([`reads_with_bicubic`]).
const IMPORT: &str = "import.import";

/// True when the Filter of an Import node is Bicubic. A node without a value has the default,
/// which is Bicubic.
fn reads_with_bicubic(graph: &GraphSnapshot, id: NodeId) -> bool {
    let filter = graph.node(id).and_then(|n| n.params.get("filter"));
    !matches!(filter, Some(ParamValue::Enum(f)) if f != "bicubic")
}

/// What a build uses that gave another result in an earlier version. Only such a build gets
/// another key; every other build goes on after an update.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeyMarks {
    /// A node of the build enlarges a mask.
    pub enlarges_mask: bool,
    /// A node of the build enlarges an output that cannot go below 0
    /// ([`Upsample::SmoothFromZero`]).
    pub enlarges_from_zero: bool,
    /// The build has a climate node.
    pub climate: bool,
    /// The build reads a file with Bicubic.
    pub bicubic_import: bool,
    /// The build has a Hydraulic Erosion node.
    pub lake_deposits: bool,
}

/// blake3 over everything that changes the results of a build.
pub(crate) fn build_key(
    input: &BuildInput<'_>,
    world: &WorldInfo,
    region: &Region,
    marks: KeyMarks,
) -> String {
    let p = input.profile;
    let mut h = blake3::Hasher::new();
    let mut put = |b: &[u8]| {
        h.update(&(b.len() as u64).to_le_bytes());
        h.update(b);
    };
    put(&serde_json::to_vec(input.graph.doc()).unwrap_or_default());
    put(&serde_json::to_vec(world).unwrap_or_default());
    put(&serde_json::to_vec(region).unwrap_or_default());
    put(&p.tile.to_le_bytes());
    put(&p.context_res.to_le_bytes());
    put(&(input.resources.len() as u64).to_le_bytes());
    for id in input.graph.doc().nodes.keys() {
        put(&id.0.to_le_bytes());
    }
    // Up to version 1.1.2 a wire after an empty slot moved down one layer. A build that such a
    // version started must not go on with the tiles of the other rule.
    if has_empty_slot(input) {
        put(b"empty slots keep their number");
    }
    // Up to version 1.1.2 an enlarged mask could go outside 0 to 1. Same reason.
    if marks.enlarges_mask {
        put(b"enlarged masks stay between 0 and 1");
    }
    // Up to version 1.1.3 an enlarged canopy height could go below 0. Same reason.
    if marks.enlarges_from_zero {
        put(b"enlarged heights stay above 0");
    }
    // Up to version 1.1.3 high mountains got far too much rain. Same reason.
    if marks.climate {
        put(b"air goes around high mountains");
    }
    // Up to version 1.1.3 Bicubic went outside the heights of the image. Same reason.
    if marks.bicubic_import {
        put(b"an import stays in the range of its image");
    }
    // Up to version 1.1.5 the sediment of a lake stood as walls in the water. Same reason.
    if marks.lake_deposits {
        put(b"sediment covers the bed of a lake");
    }
    h.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The disk estimate of a grid mesh is an upper bound of the written file: OBJ text needed
    /// 133 bytes per vertex on a 1024 canyon (the estimate counted 46, the binary PLY size).
    #[test]
    fn obj_meshes_are_estimated_as_text() {
        assert_eq!(mesh_bytes_per_vertex(OutFormat::PlyMesh), 46);
        assert!(mesh_bytes_per_vertex(OutFormat::Obj) >= 133);
    }

    #[test]
    fn the_peak_counts_the_results_that_the_engine_keeps() {
        assert_eq!(peak_bytes(8000, 5000, 3000), 5000, "a small build");
        assert_eq!(peak_bytes(8000, 5000, 7000), 7000);
        assert_eq!(
            peak_bytes(8000, 5000, 90_000),
            8000,
            "results go when it is full"
        );
        assert_eq!(
            peak_bytes(4000, 5000, 90_000),
            5000,
            "one worker always runs"
        );
    }

    #[test]
    fn tiles_and_blocks_cover_the_region_row_major() {
        let r = Region::on_grid(1.0, 0, 0, 5000, 3000);
        let t = store_tiles(&r, 2048);
        assert_eq!(t.len(), 3 * 2);
        assert_eq!((t[2].tx, t[2].ty, t[2].region.w), (2, 0, 5000 - 4096));
        assert_eq!(t[3].region.h, 3000 - 2048);
        let total: u64 = t.iter().map(|t| t.region.pixel_count()).sum();
        assert_eq!(total, r.pixel_count());
        let b = blocks(&r, &t, 2048, BLOCK_PX);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].tiles, vec![0, 1, 3, 4]);
        assert_eq!(b[0].region.w, 4096);
        assert_eq!(b[1].tiles, vec![2, 5]);
        let b = blocks(&r, &t, 2048, 1024);
        assert_eq!(b.len(), 6, "a block holds at least one tile");
        let small_r = Region::on_grid(1.0, 0, 0, 64, 64);
        let small = store_tiles(&small_r, 16);
        assert_eq!(blocks(&small_r, &small, 16, BLOCK_PX).len(), 1);
        assert_eq!(blocks(&small_r, &small, 16, 32).len(), 4);
    }

    #[test]
    fn refine_levels_follow_plan_2_5() {
        assert_eq!(refine_levels(4096, 262_144), vec![16_384, 65_536]);
        assert_eq!(refine_levels(4096, 16_384), Vec::<u32>::new());
        assert_eq!(refine_levels(4096, 16_385), vec![16_384]);
        assert_eq!(refine_levels(1024, 1024), Vec::<u32>::new());
    }

    #[test]
    fn region_builds_snap_to_the_grid() {
        use crate::region::DRect;
        use glam::DVec2;
        let world = WorldInfo::default();
        let mut p = BuildProfile::new("r", 1024, 1024);
        assert_eq!(build_region(&world, &p).unwrap(), world.grid_region(1024));
        p.region = Some(DRect::new(
            DVec2::new(100.0, 50.0),
            DVec2::new(1000.0, 999.0),
        ));
        let r = build_region(&world, &p).unwrap();
        assert_eq!(r.px, 16.0);
        assert_eq!(r.world_px(), [6, 3]);
        assert_eq!((r.w, r.h), (63 - 6, 63 - 3));
        p.region = Some(DRect::new(DVec2::splat(-500.0), DVec2::splat(-100.0)));
        assert!(build_region(&world, &p).is_err());
    }

    #[test]
    fn tile_cache_is_capped() {
        assert_eq!(tile_cache_bytes(64 << 30), TILE_CACHE_BYTES);
        assert_eq!(tile_cache_bytes(8 << 30), 1 << 30);
    }
}
