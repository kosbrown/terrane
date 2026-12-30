//! "Generate heightmap": a ready-made height chain for a user who has no height image (M4
//! guide, user request of 2026-12-23 "if heightmap not imported, have a button to generate
//! one"). The Welcome sheet, the Import heightmap file browser and an Import node without a
//! file offer it.
//!
//! A [`GenKind`] is a short chain of existing nodes with good defaults (no new node type):
//!
//! | Kind | Chain |
//! |---|---|
//! | Hills | Noise (fBm) |
//! | Mountains | Noise (foothills) -> Landform (Range) |
//! | Ridged range | Noise (Ridged) |
//! | Dunes | Noise (desert floor) -> Wind Sand |
//! | Island | Noise (sea floor) -> Landform (Isle) -> Water Bodies (the sea) |
//! | Uniform | Noise (fBm) -> Seamless Tile (the edges join) |
//! | Continent | Noise (sea floor) -> Landform (Isle, the continent) -> Landform (Range, on the continent's mask) -> Water Bodies |
//! | Archipelago | Noise (the islands) -> Landform (Dome, groups them) -> Remap (land and sea) -> Water Bodies |
//! | Atoll | Noise (deep floor) -> Landform (Isle, ring profile) -> Water Bodies |
//! | World map | Noise (continents) -> Seamless Tile -> Remap (land and sea) -> Water Bodies |
//! | Equirectangular | Sphere Noise (a planet) -> Remap (land and sea) -> Water Bodies |
//!
//! The design of the last six is `docs/dev/gen-kinds/design.md`: each is a chain of existing
//! nodes with existing parameters. The kinds with a sea set the world's sea level
//! ([`GenSettings::world`], [`GenSettings::applied_to`]); World map and Equirectangular want a
//! world twice as wide as it is deep ([`GenKind::preferred_aspect`]).
//!
//! The values scale with the world size and the height the user picks, so every kind fills the
//! world and the height range. One seed sets the seeds of every node of the chain
//! ([`node_seed`]); the same settings give the same graph, and so the same heights.
//!
//! [`starter`] makes a new document (the chain, a Palette Map and the height and colour Outputs,
//! like the Import starter document); [`replace_plan`] puts the chain where an Import node
//! without a file was (one undo step: the Import node goes, its Height wires move to the
//! chain). Every chain is recorded in the document setting [`GENERATED_SETTING`], so the
//! inspector can offer a new seed, the Refine chips and "Save as heightmap..."
//! ([`save_heightmap`]: a 16-bit PNG and its [`ImageSidecar`], which the Import heightmap
//! command reads back with the same world and height range).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, TryRecvError, bounded};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use terrane_core::ctx::Quality;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::common::Norm;
use terrane_core::io::image_out::{FieldEncoding, encode_field};
use terrane_core::ops::fmath;
use terrane_core::params::{GradientStop, GradientValue, ParamValue, Params, Transform2D};
use terrane_core::project::format::Project;
use terrane_core::project::resources::write_atomic;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;

use crate::action::PanelAction;
use crate::edits::{Edit, FrameDoc, Transaction};
use crate::import::{
    DEFAULT_PIXEL_M, IMPORT_TYPE, ImageSidecar, MESH_WORLD_M, OUTPUT_TYPE, PALETTE_MAP_TYPE,
    default_high, output_node, palette_map_node, writes,
};
use crate::panel::PanelId;
use crate::refine::{FRAMES_SETTING, NODE_STEP_X, ROW_STEP_Y, frame_rect};

/// Panel id of the generate controller (the sidebar crate's `GenerateFlowPanel`).
pub const GENERATE_PANEL: PanelId = PanelId("generate");

/// Where a generation goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenTarget {
    /// A new document (asks first when the open one has unsaved changes).
    NewDocument,
    /// In the place of this Import node (one undo step).
    ReplaceImport(NodeId),
}

/// "Generate heightmap" from a button (Welcome sheet, inspector): open the sheet for `target`.
/// Sent with `Action::Panel(GENERATE_PANEL, ..)`.
#[derive(Debug)]
pub struct GenerateRequest {
    pub target: GenTarget,
}

impl PanelAction for GenerateRequest {
    fn label(&self) -> String {
        UNDO_LABEL.to_string()
    }
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }
}

/// Document setting that records the generated chains (a list of [`Generated`], oldest first).
pub const GENERATED_SETTING: &str = "generate.heightmap";
/// Title of the graph frame around the generated nodes.
pub const GENERATE_FRAME: &str = "Generate";
/// The label of every button that opens the Generate heightmap sheet, and the sheet's title.
pub const TITLE: &str = "Generate heightmap";
/// Label of the undo step of a generation.
pub const UNDO_LABEL: &str = TITLE;
/// The button (and undo step) that picks the next seed.
pub const RESEED_LABEL: &str = "New seed";
/// The button that saves the generated height as a file.
pub const SAVE_AS_LABEL: &str = "Save as heightmap...";
/// World edge of a generated document, in metres: the Import command's default world (the
/// Imported Heightmap template's 8 km).
pub const DEFAULT_WORLD_M: f64 = MESH_WORLD_M;
/// Smallest and largest world edge the sheet accepts, in metres (the Import starter's limits).
pub const WORLD_EDGE_RANGE_M: (f64, f64) = crate::import::WORLD_EDGE_RANGE_M;
/// Smallest and largest height the sheet accepts, in metres.
pub const HIGH_RANGE_M: (f64, f64) = (50.0, 8000.0);
/// The seed of a new sheet (the templates start at small seeds too).
pub const FIRST_SEED: u64 = 1;
/// Seeds stay below this, so the field shows a short number.
pub const SEED_LIMIT: u64 = 100_000;
/// Most pixels on the longer edge of a saved heightmap (16 MP; a larger world gets a coarser
/// pixel).
pub const MAX_SAVE_PX: u32 = 4096;
/// Thread name of the evaluation jobs of this module.
const JOB_THREAD: &str = "terrane-generate";

/// A kind of generated terrain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GenKind {
    Hills,
    Mountains,
    RidgedRange,
    Dunes,
    Island,
    Uniform,
    Continent,
    Archipelago,
    Atoll,
    World,
    Equirectangular,
}

impl GenKind {
    /// Every kind, in the order the sheet shows them.
    /// The five kinds of M4 keep their places; new kinds come after them.
    pub const ALL: [GenKind; 11] = [
        GenKind::Hills,
        GenKind::Mountains,
        GenKind::RidgedRange,
        GenKind::Dunes,
        GenKind::Island,
        GenKind::Uniform,
        GenKind::Continent,
        GenKind::Archipelago,
        GenKind::Atoll,
        GenKind::World,
        GenKind::Equirectangular,
    ];

    /// Stable id for scripts and the document setting.
    pub const fn id(self) -> &'static str {
        match self {
            GenKind::Hills => "hills",
            GenKind::Mountains => "mountains",
            GenKind::RidgedRange => "ridged_range",
            GenKind::Dunes => "dunes",
            GenKind::Island => "island",
            GenKind::Uniform => "uniform",
            GenKind::Continent => "continent",
            GenKind::Archipelago => "archipelago",
            GenKind::Atoll => "atoll",
            GenKind::World => "world",
            GenKind::Equirectangular => "equirectangular",
        }
    }

    /// The label in the sheet.
    pub const fn label(self) -> &'static str {
        match self {
            GenKind::Hills => "Hills",
            GenKind::Mountains => "Mountains",
            GenKind::RidgedRange => "Ridged range",
            GenKind::Dunes => "Dunes",
            GenKind::Island => "Island",
            GenKind::Uniform => "Uniform",
            GenKind::Continent => "Continent",
            GenKind::Archipelago => "Archipelago",
            GenKind::Atoll => "Atoll",
            // not "World": the app uses that word for the world settings
            GenKind::World => "World map",
            GenKind::Equirectangular => "Equirectangular",
        }
    }

    /// One sentence on the result (the sheet's caption and the hover text).
    pub const fn description(self) -> &'static str {
        match self {
            GenKind::Hills => "Rolling hills over all of the world.",
            GenKind::Mountains => "A mountain range on low foothills.",
            GenKind::RidgedRange => "Sharp crests and narrow valleys.",
            GenKind::Dunes => "Sand dunes made by the wind on a flat floor.",
            GenKind::Island => "An island in the sea, with a beach.",
            GenKind::Uniform => {
                "Even relief over all of the world, with edges that join with no seam."
            }
            GenKind::Continent => "A large land with mountains and lowlands, in the sea.",
            GenKind::Archipelago => "Many islands of different sizes in the sea.",
            GenKind::Atoll => "A ring of low islands around a shallow lagoon, in a deep sea.",
            GenKind::World => {
                "Continents and islands in oceans, with east and west edges that join."
            }
            GenKind::Equirectangular => {
                "A planet map in longitude and latitude, with east and west edges that join."
            }
        }
    }

    /// The kind with this id.
    pub fn parse(id: &str) -> Option<GenKind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// The node types of the chain.
    pub fn node_types(self) -> &'static [&'static str] {
        match self {
            GenKind::Hills | GenKind::RidgedRange => &[NOISE_TYPE],
            GenKind::Mountains => &[NOISE_TYPE, LANDFORM_TYPE],
            GenKind::Island => &[NOISE_TYPE, LANDFORM_TYPE, WATER_BODIES_TYPE],
            GenKind::Dunes => &[NOISE_TYPE, WIND_SAND_TYPE],
            GenKind::Uniform => &[NOISE_TYPE, SEAMLESS_TILE_TYPE],
            GenKind::Continent => &[NOISE_TYPE, LANDFORM_TYPE, LANDFORM_TYPE, WATER_BODIES_TYPE],
            GenKind::Archipelago => &[NOISE_TYPE, LANDFORM_TYPE, REMAP_TYPE, WATER_BODIES_TYPE],
            GenKind::Atoll => &[NOISE_TYPE, LANDFORM_TYPE, WATER_BODIES_TYPE],
            GenKind::World => &[
                NOISE_TYPE,
                SEAMLESS_TILE_TYPE,
                REMAP_TYPE,
                WATER_BODIES_TYPE,
            ],
            GenKind::Equirectangular => &[SPHERE_NOISE_TYPE, REMAP_TYPE, WATER_BODIES_TYPE],
        }
    }

    /// True when the kind makes a sea (its world gets a sea level above the lowest point).
    pub fn has_sea(self) -> bool {
        sea_share(self) > 0.0
    }

    /// The width over the depth of the world the kind is made for, if it needs one: the two
    /// map kinds want 2:1 (Equirectangular for true shapes; World map as world maps are).
    pub fn preferred_aspect(self) -> Option<f64> {
        match self {
            GenKind::World | GenKind::Equirectangular => Some(MAP_ASPECT),
            _ => None,
        }
    }

    /// True when every node of the chain is installed.
    pub fn available(self, reg: &Registry) -> bool {
        self.node_types().iter().all(|t| reg.spec(t).is_some())
    }
}

/// The number of kinds of M4 at the start of [`GenKind::ALL`].
const M4_KINDS: usize = 5;
/// Type id of the Noise node.
pub const NOISE_TYPE: &str = "basic.noise";
/// Type id of the Landform node.
pub const LANDFORM_TYPE: &str = "landform.landform";
/// Type id of the Wind Sand node.
pub const WIND_SAND_TYPE: &str = "aeolian.wind_sand";
/// Type id of the Water Bodies node.
pub const WATER_BODIES_TYPE: &str = "water.water_bodies";
/// Type id of the Seamless Tile node.
pub const SEAMLESS_TILE_TYPE: &str = "compose.seamless_tile";
/// Type id of the Remap node.
pub const REMAP_TYPE: &str = "basic.remap";
/// Type id of the Sphere Noise node.
pub const SPHERE_NOISE_TYPE: &str = "form3d.sphere_noise";
/// Width over depth of a map world (World map, Equirectangular): longitude spans twice the
/// latitude.
pub const MAP_ASPECT: f64 = 2.0;

/// What the sheet asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GenSettings {
    pub kind: GenKind,
    /// World width and depth in metres.
    pub size_m: [f64; 2],
    /// The highest point of the world in metres (the lowest is 0).
    pub high_m: f64,
    pub seed: u64,
}

impl Default for GenSettings {
    /// Hills on the Import command's default world: 8,192 m square, 800 m high.
    fn default() -> Self {
        let size_m = [DEFAULT_WORLD_M; 2];
        Self {
            kind: GenKind::Hills,
            size_m,
            high_m: default_high(size_m),
            seed: FIRST_SEED,
        }
    }
}

impl GenSettings {
    /// The default settings of `kind` for a new document: the default world, with the kind's
    /// aspect when it has one (8,192 x 4,096 m for the map kinds).
    pub fn for_kind(kind: GenKind) -> Self {
        let mut s = Self {
            kind,
            ..Self::default()
        };
        if let Some(aspect) = kind.preferred_aspect() {
            s.size_m[1] = s.size_m[0] / aspect;
        }
        s
    }

    /// The settings of a world: its size and top height (for a generation into an open
    /// document, where the world is shared).
    pub fn for_world(kind: GenKind, world: &WorldInfo, seed: u64) -> Self {
        let size = world.rect.size();
        Self {
            kind,
            size_m: [size.x, size.y],
            high_m: f64::from(world.height_range.1),
            seed,
        }
        .clamped()
    }

    /// The settings with every value in its range (non-finite values take the defaults).
    pub fn clamped(self) -> Self {
        let d = Self::default();
        let edge = |v: f64, fallback: f64| {
            if v.is_finite() {
                v.clamp(WORLD_EDGE_RANGE_M.0, WORLD_EDGE_RANGE_M.1)
            } else {
                fallback
            }
        };
        Self {
            kind: self.kind,
            size_m: [
                edge(self.size_m[0], d.size_m[0]),
                edge(self.size_m[1], d.size_m[1]),
            ],
            high_m: if self.high_m.is_finite() {
                self.high_m.clamp(HIGH_RANGE_M.0, HIGH_RANGE_M.1)
            } else {
                d.high_m
            },
            seed: self.seed % SEED_LIMIT,
        }
    }

    /// The world of a generated document: the size at the origin, heights 0 to High, the sea
    /// at the kind's sea level.
    pub fn world(&self) -> WorldInfo {
        let mut w = WorldInfo::default();
        w.rect.min = glam::DVec2::ZERO;
        w.rect.max = glam::DVec2::new(self.size_m[0], self.size_m[1]);
        w.height_range = (0.0, self.high_m as f32);
        w.sea_level = (self.high_m * sea_share(self.kind)) as f32;
        w
    }

    /// The size and height of this generation applied to the world of an open document, which
    /// the other nodes share: origin and seed are kept, and so are a Low below 0 m and the sea
    /// level. An Island in a document without a sea (sea level at or below 0 m, its sea floor)
    /// gets the Island's sea level. The other kinds with a sea always set theirs: their shape is
    /// built around it (an atoll's rim stands just above it).
    pub fn applied_to(&self, world: &WorldInfo) -> WorldInfo {
        let mut w = world.clone();
        w.rect.max = w.rect.min + glam::DVec2::new(self.size_m[0], self.size_m[1]);
        let high = self.high_m as f32;
        w.height_range = (world.height_range.0.min(0.0), high);
        let sets_sea = match self.kind {
            GenKind::Island => w.sea_level <= 0.0,
            kind => kind.has_sea(),
        };
        if sets_sea {
            w.sea_level = (self.high_m * sea_share(self.kind)) as f32;
        }
        w.sea_level = w.sea_level.min(high);
        w
    }
}

/// The next seed of "New seed": a fixed pseudo-random walk (SplitMix64), so a script that
/// presses New seed gets the same terrain on every run, and a person still sees a new one.
pub fn next_seed(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // never the same seed again at once
    let next = z % SEED_LIMIT;
    if next == seed % SEED_LIMIT {
        (next + 1) % SEED_LIMIT
    } else {
        next
    }
}

/// The seed of node `index` of a chain: the chain's seed plus the index, so each node has its
/// own pattern and one seed gives one terrain.
pub const fn node_seed(seed: u64, index: usize) -> u64 {
    seed.wrapping_add(index as u64)
}

/// The record of a generated chain in the document ([`GENERATED_SETTING`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generated {
    pub kind: GenKind,
    pub seed: u64,
    /// The chain's nodes, first to last.
    pub nodes: Vec<NodeId>,
}

impl Generated {
    /// The last node of the generated chain (the one whose height the rest of the graph uses).
    pub fn end(&self) -> Option<NodeId> {
        self.nodes.last().copied()
    }

    /// True when every node of the chain is in `project`.
    fn is_whole_in(&self, project: &Project) -> bool {
        !self.nodes.is_empty()
            && self
                .nodes
                .iter()
                .all(|n| project.graph.nodes.contains_key(n))
    }
}

/// Every generated chain of a document whose nodes are all still there, oldest first.
pub fn generated_all(project: &Project) -> Vec<Generated> {
    let Some(value) = project.settings.get(GENERATED_SETTING) else {
        return Vec::new();
    };
    // a document of the first version holds one record, not a list
    let records = serde_json::from_value::<Vec<Generated>>(value.clone())
        .or_else(|_| serde_json::from_value::<Generated>(value.clone()).map(|g| vec![g]))
        .unwrap_or_default();
    records
        .into_iter()
        .filter(|g| g.is_whole_in(project))
        .collect()
}

/// The generated chain that `node` belongs to.
pub fn generated_for(project: &Project, node: NodeId) -> Option<Generated> {
    generated_all(project)
        .into_iter()
        .find(|g| g.nodes.contains(&node))
}

/// The generated chain a command means (Save as heightmap): the one a selected node belongs
/// to, else the newest.
pub fn generated_for_selection(project: &Project, selection: &[NodeId]) -> Option<Generated> {
    let all = generated_all(project);
    let selected = all
        .iter()
        .find(|g| selection.iter().any(|n| g.nodes.contains(n)))
        .cloned();
    selected.or_else(|| all.last().cloned())
}

/// The setting value with `record` in place of the record of the same nodes (or added last).
fn records_with(project: &Project, record: &Generated) -> Option<Value> {
    let mut all = generated_all(project);
    match all.iter_mut().find(|g| g.nodes == record.nodes) {
        Some(g) => *g = record.clone(),
        None => all.push(record.clone()),
    }
    serde_json::to_value(all).ok()
}

/// The nodes of a generated chain, not yet in a graph.
#[derive(Clone, Debug)]
pub struct Chain {
    /// The nodes, first to last; positions are relative to the first node.
    pub nodes: Vec<NodeDoc>,
    /// Wires between them: (from index, output, to index, input).
    pub wires: Vec<(usize, &'static str, usize, &'static str)>,
}

impl Chain {
    /// The output of the last node that carries the height.
    pub const HEIGHT_OUT: &'static str = "height";
}

/// The chain of a kind with values scaled to the world and the height. Each node feeds its
/// height into the next one; a few take more wires from earlier nodes ([`Step::extra`]).
pub fn chain(s: &GenSettings) -> Chain {
    let s = s.clamped();
    let mut nodes = Vec::new();
    let mut wires = Vec::new();
    for (i, step) in steps(&s).into_iter().enumerate() {
        let mut n = step.node;
        n.params.set("seed", ParamValue::Seed(node_seed(s.seed, i)));
        n.pos = [i as f32 * NODE_STEP_X, 0.0];
        if let Some(input) = step.input {
            wires.push((i - 1, Chain::HEIGHT_OUT, i, input));
        }
        for (from, output, input) in step.extra {
            wires.push((from, output, i, input));
        }
        nodes.push(n);
    }
    Chain { nodes, wires }
}

/// One node of a chain and its wires.
struct Step {
    node: NodeDoc,
    /// The input of this node that takes the height of the node before it.
    input: Option<&'static str>,
    /// More wires into this node: (from index, output, input).
    extra: Vec<(usize, &'static str, &'static str)>,
}

impl Step {
    /// The first node of a chain (no input).
    fn first(node: NodeDoc) -> Self {
        Self {
            node,
            input: None,
            extra: Vec::new(),
        }
    }

    /// A node whose `input` takes the height of the node before it.
    fn fed(node: NodeDoc, input: &'static str) -> Self {
        Self {
            input: Some(input),
            ..Self::first(node)
        }
    }

    /// The same step with one more wire: `output` of node `from` into `input`.
    fn with_wire(mut self, from: usize, output: &'static str, input: &'static str) -> Self {
        self.extra.push((from, output, input));
        self
    }
}

/// The steps of `s`'s kind (settings already clamped).
fn steps(s: &GenSettings) -> Vec<Step> {
    let edge = s.size_m[0].min(s.size_m[1]);
    let h = s.high_m;
    match s.kind {
        GenKind::Hills => vec![Step::first(noted(
            noise("fbm", 0.35 * edge, h, 0.0, 0.45),
            "Rolling hills. Period sets their size, Amplitude their height.",
        ))],
        GenKind::RidgedRange => vec![Step::first(noted(
            noise("ridged", 0.45 * edge, h, 0.0, 0.5),
            "Sharp crests from ridged noise. Roughness adds small ridges.",
        ))],
        GenKind::Mountains => vec![
            Step::first(noted(
                noise("ridged", 0.25 * edge, 0.25 * h, 0.0, 0.55),
                "Ridged foothills under the range.",
            )),
            Step::fed(
                noted(
                    mountain_range(edge, h),
                    "The mountain range. Turn it with Placement; Height sets the summits.",
                ),
                "base",
            ),
        ],
        GenKind::Island => vec![
            Step::first(noted(
                noise("fbm", 0.3 * edge, 0.08 * h, 0.0, 0.5),
                "The sea floor around the island.",
            )),
            Step::fed(
                noted(
                    island(edge, h, s.seed),
                    "The island. Size and Height shape it; Seed gives another outline.",
                ),
                "base",
            ),
            sea_step(),
        ],
        GenKind::Dunes => vec![
            Step::first(noted(
                noise("fbm", 0.5 * edge, 0.15 * h, 0.1 * h, 0.4),
                "The desert floor under the sand.",
            )),
            Step::fed(
                noted(
                    wind_sand((DUNE_SAND_SHARE * h).clamp(DUNE_SAND_M.0, DUNE_SAND_M.1)),
                    "Wind builds dunes. Wind from sets the direction; Sand depth the size.",
                ),
                "height",
            ),
        ],
        GenKind::Uniform => uniform_steps(edge, h),
        GenKind::Continent => continent_steps(edge, h, s.seed),
        GenKind::Archipelago => archipelago_steps(edge, h, s.seed),
        GenKind::Atoll => atoll_steps(edge, h, s.seed),
        GenKind::World => world_map_steps(edge, h),
        GenKind::Equirectangular => equirectangular_steps(s.size_m[0], h),
    }
}

/// Water Bodies with its defaults: the sea at the world's sea level, and lakes inland.
fn sea_step() -> Step {
    Step::fed(
        noted(
            NodeDoc::new(WATER_BODIES_TYPE),
            "The sea at the world's sea level, plus lakes inland.",
        ),
        "height",
    )
}

/// Uniform: even fBm relief, made to tile by Seamless Tile.
fn uniform_steps(edge: f64, h: f64) -> Vec<Step> {
    vec![
        Step::first(noted(
            noise("fbm", UNIFORM_PERIOD_SHARE * edge, h, 0.0, 0.5),
            "Even relief. Period sets the size of the hills, Amplitude their height.",
        )),
        Step::fed(
            noted(
                seamless_tile(UNIFORM_TILE_MODE, UNIFORM_TILE_BORDER_PERCENT),
                "Joins the edges, so copies of the terrain fit side by side.",
            ),
            "height",
        ),
    ]
}

/// Continent: a sea floor, the continent (an Isle with a plateau profile), a mountain range
/// whose profile mask is the continent's footprint (so it stays on the land), and the sea.
fn continent_steps(edge: f64, h: f64, seed: u64) -> Vec<Step> {
    vec![
        Step::first(noted(
            noise("fbm", 0.3 * edge, 0.08 * h, 0.0, 0.5),
            "The sea floor around the continent.",
        )),
        Step::fed(
            noted(
                continent(edge, h, seed),
                "The continent. Size and Height shape it; Seed gives another coast.",
            ),
            "base",
        ),
        Step::fed(
            noted(
                continent_range(edge, h, seed),
                "The mountains of the continent. They stay on the land.",
            ),
            "base",
        )
        .with_wire(1, "mask", "profile_mask"),
        sea_step(),
    ]
}

/// Archipelago: small-period noise whose high points are islands, a low wide dome that
/// gathers them near the middle, and a land-and-sea curve that keeps most islands low.
fn archipelago_steps(edge: f64, h: f64, seed: u64) -> Vec<Step> {
    vec![
        Step::first(noted(
            noise("fbm", 0.09 * edge, 0.6 * h, 0.0, 0.55),
            "The islands: the high points of the noise are above the sea.",
        )),
        Step::fed(
            noted(
                archipelago_dome(edge, h, seed),
                "Lifts the middle, so the islands come together there.",
            ),
            "base",
        ),
        Step::fed(
            noted(
                remap(
                    ARCHIPELAGO_RAW_TOP * h,
                    h,
                    land_sea_curve(ARCHIPELAGO_COAST_IN, sea_share(GenKind::Archipelago)),
                ),
                "Keeps most islands low and makes the high ones into mountains.",
            ),
            "height",
        ),
        sea_step(),
    ]
}

/// Atoll: a deep floor and a reef ring (an Isle with a ring profile) whose rim stands just
/// above the sea; the Isle's own detail breaks the rim into islets.
fn atoll_steps(edge: f64, h: f64, seed: u64) -> Vec<Step> {
    vec![
        Step::first(noted(
            noise("fbm", 0.3 * edge, 0.08 * h, 0.0, 0.5),
            "The deep sea floor.",
        )),
        Step::fed(
            noted(
                atoll(edge, h, seed),
                "The reef ring. The curve makes the rim and the lagoon; Height puts the rim near \
                 the sea.",
            ),
            "base",
        ),
        sea_step(),
    ]
}

/// World map: warped fBm continents, made to wrap by Seamless Tile, then the land-and-sea
/// curve. Seamless Tile comes before the curve, on the smooth noise, where a join is hardest
/// to see; the curve is pointwise and Water Bodies passes the height through, so the end
/// height wraps as the tile does.
fn world_map_steps(edge: f64, h: f64) -> Vec<Step> {
    let mut continents = noise("fbm", WORLD_PERIOD_SHARE * edge, h, 0.0, 0.55);
    continents
        .params
        .set("warp", ParamValue::Float(WORLD_WARP_SHARE * edge));
    vec![
        Step::first(noted(continents, "The continents and oceans.")),
        Step::fed(
            noted(
                seamless_tile("best_cut", WORLD_TILE_BORDER_PERCENT),
                "Joins the edges, so the map wraps from east to west.",
            ),
            "height",
        ),
        Step::fed(
            noted(
                remap(
                    WORLD_RAW_TOP * h,
                    h,
                    land_sea_curve(WORLD_COAST_IN, sea_share(GenKind::World)),
                ),
                "Makes the coasts, the shelf and the mountains from the noise.",
            ),
            "height",
        ),
        sea_step(),
    ]
}

/// Equirectangular: noise on a sphere whose circumference is the world width (so the map
/// wraps and the poles are right), then the land-and-sea curve.
fn equirectangular_steps(width: f64, h: f64) -> Vec<Step> {
    vec![
        Step::first(noted(
            sphere_noise(width, h),
            "Noise on a sphere: the map wraps and the poles are right.",
        )),
        Step::fed(
            noted(
                remap(
                    EQUIRECT_RAW_TOP * h,
                    h,
                    land_sea_curve(EQUIRECT_COAST_IN, sea_share(GenKind::Equirectangular)),
                ),
                "Makes the coasts, the shelf and the mountains from the noise.",
            ),
            "height",
        ),
        sea_step(),
    ]
}

/// Sand depth of Dunes as a share of the height (the Dune Field template: 15 m on 1 km).
const DUNE_SAND_SHARE: f64 = 0.03;
/// Smallest and largest sand depth of Dunes, in metres (the node's soft range).
const DUNE_SAND_M: (f64, f64) = (2.0, 40.0);

/// Footprint radius of the Mountains range as a share of the shorter world edge.
const MOUNTAIN_SIZE_SHARE: f64 = 0.6;
/// Height of the Mountains range as a share of the world's height. A Range reaches about 0.6
/// of its Height at the crest, so with the foothills under it the summits come near the top
/// of the world's range, above the Palette Map's snow line (0.78).
const MOUNTAIN_HEIGHT_SHARE: f64 = 1.1;
/// Scale of the Mountains footprint along and across the range: a long, narrow range.
const MOUNTAIN_STRETCH: [f64; 2] = [1.0, 0.6];
/// Turn of the Mountains range, in degrees (the Mountain Range template's 30 degrees).
const MOUNTAIN_TURN_DEG: f64 = 30.0;
/// Ridge sharpness of the Mountains range (the node's default is 0.5): thin crests.
const MOUNTAIN_SHARPNESS: f64 = 0.75;
/// Surface detail of the Mountains range (the node's default is 0.5): gullies between crests.
const MOUNTAIN_ROUGHNESS: f64 = 0.7;
/// The Island outline is turned by one of this many steps over half a turn, chosen by the seed.
const ISLAND_TURNS: u64 = 6;
/// Scale of the Island footprint along and across its long axis.
const ISLAND_STRETCH: [f64; 2] = [1.3, 0.8];

/// Period of Uniform's noise as a share of the shorter edge: smaller, more even features
/// than Hills (0.35), so no one hill or hollow fills the middle.
const UNIFORM_PERIOD_SHARE: f64 = 0.2;
/// Join of Uniform's Seamless Tile. Cross-fade, not Best cut: on even relief with no coast
/// the best cut steps from row to row and leaves short streaks and smooth smears in the border
/// band (look round 1, seeds 1 to 3 at 1,024 px); the cross-fade keeps the relief even there.
const UNIFORM_TILE_MODE: &str = "cross_fade";
/// Border band of Uniform's Seamless Tile, in per cent of the world side (the node's default).
const UNIFORM_TILE_BORDER_PERCENT: f64 = 20.0;
/// Border band of World map's Seamless Tile, in per cent: narrower than Uniform's, so more of
/// the map is the plain noise.
const WORLD_TILE_BORDER_PERCENT: f64 = 15.0;
/// Period of World map's noise as a share of the shorter edge (about seven large features
/// across the width of a 2:1 map). At 0.35 the land share of a seed was 31 to 40 % for seeds
/// 1 to 3; at 0.28 the 70th percentile of the noise moves half as much from seed to seed.
const WORLD_PERIOD_SHARE: f64 = 0.28;
/// World map's raw top as a share of the height: the highest raw value of seeds 1 to 16 is
/// 0.71 to 0.81, so the largest continents reach the steep top of the curve (mountains);
/// with the raw top at the full height the summits stayed under 0.45 of the height.
const WORLD_RAW_TOP: f64 = 0.76;
/// Period of Equirectangular's Sphere Noise as a share of the world width (the equator):
/// about ten large features round the equator. At 0.2 the pole rows, which an equirectangular
/// map stretches over many pixels, held few large features, and the land share of a seed was
/// 25 to 49 % for seeds 1 to 3.
const EQUIRECT_PERIOD_SHARE: f64 = 0.1;
/// Equirectangular's raw top as a share of the height: the highest raw value of seeds 1 to 16
/// is 0.67 to 0.74 (see World map's raw top). Not lower: the map stretches the pole rows, so a
/// summit clamped flat at the top near a pole shows as a large white plateau (0.71 did so).
const EQUIRECT_RAW_TOP: f64 = 0.73;
/// Domain warp of World map's noise as a share of the shorter edge: bent, less round coasts.
const WORLD_WARP_SHARE: f64 = 0.06;
/// Turn of Continent's range against the continent's long axis, in degrees.
const RANGE_TURN_DEG: f64 = 20.0;
/// How far Continent's range moves off the continent's long axis, as a share of the shorter
/// edge: a coastal range on one side, wide lowlands on the other.
const RANGE_OFFSET_SHARE: f64 = 0.08;
/// Scale of the Continent footprint along and across its long axis.
const CONTINENT_STRETCH: [f64; 2] = [1.3, 0.85];
/// Height of Archipelago's dome as a share of the height. About 1.5 standard deviations of the
/// noise: the middle is about 30 % land in many islands, the edges nearly none. A higher dome
/// (0.2) joins the middle islands into one land of 50 to 90 % of the land (seeds 1 to 16).
const ARCHIPELAGO_DOME_SHARE: f64 = 0.12;
/// Archipelago's raw top as a share of the height: the highest raw value of seeds 1 to 16 is
/// 0.54 to 0.59 (the noise reaches only a part of its amplitude 0.6, plus the dome 0.12), so
/// the largest islands reach the steep top of the curve; higher values are clamped.
const ARCHIPELAGO_RAW_TOP: f64 = 0.58;
/// The coast of the land-and-sea curves, as a share of each kind's raw top (calibrated, design
/// section 7, seeds 1 to 16 on the default world at 128 px): the raw height above which a pixel
/// is land. Archipelago: 12 % land (seed values 0.714 to 0.733, median 0.722; 25 to 44
/// islands of 4 px or more, the largest 18 to 58 % of the land).
const ARCHIPELAGO_COAST_IN: f32 = 0.72;
/// World map: 30 % land (seed values 0.704 to 0.733 of the raw top, median 0.711).
const WORLD_COAST_IN: f32 = 0.71;
/// Equirectangular: 30 % land (seed values 0.713 to 0.751 of the raw top, median 0.730).
const EQUIRECT_COAST_IN: f32 = 0.73;
/// The Atoll's side view from the footprint edge (0) to the centre (1), times its Height: a
/// steep outer reef slope, the rim at 0.2, and a flat lagoon floor a little below the rim.
const ATOLL_PROFILE: [[f32; 2]; 7] = [
    [0.0, 0.0],
    [0.08, 0.45],
    [0.16, 0.96],
    [0.2, 1.0],
    [0.26, 0.93],
    [0.34, 0.87],
    [1.0, 0.87],
];
/// Height of the Atoll's ring as a share of the height: with the floor under it, the rim
/// stands about 0.02 of the height above the sea (Atoll's sea share is 0.6). Calibrated on
/// seeds 1 to 16 at 128 px: land 1.5 to 2.1 % (0.6 gives 0.5 %, too little), 13 to 29 islets,
/// and the lagoon is sea for every seed (0.64 closes the ring into 3 to 12 pieces).
const ATOLL_HEIGHT_SHARE: f64 = 0.62;
/// Scale of the Atoll footprint along and across its long axis.
const ATOLL_STRETCH: [f64; 2] = [1.15, 0.9];

/// Sea level of a kind as a share of the height: Island has a sea a little above its sea
/// floor (the floor stays under water, the beach is near this level); Continent, Archipelago,
/// Atoll and the two map kinds have the sea their shapes are built around; the other kinds
/// keep the sea at the lowest point (no water until the user asks for it).
fn sea_share(kind: GenKind) -> f64 {
    match kind {
        GenKind::Island => 0.1,
        GenKind::Continent => 0.12,
        GenKind::Archipelago => 0.25,
        GenKind::Atoll => 0.6,
        GenKind::World | GenKind::Equirectangular => 0.3,
        GenKind::Hills
        | GenKind::Mountains
        | GenKind::RidgedRange
        | GenKind::Dunes
        | GenKind::Uniform => 0.0,
    }
}

/// The ids of the nodes of a generated document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenIds {
    pub chain: Vec<NodeId>,
    pub palette_map: Option<NodeId>,
    pub height_out: NodeId,
    pub colour_out: Option<NodeId>,
}

/// A new document with the generated chain, a Palette Map (Natural, World range) and the height
/// and colour Outputs, in frames like the Import starter document. Errors when a node of the
/// kind is not installed.
pub fn starter(s: &GenSettings, reg: &Registry) -> Result<(Project, GenIds), String> {
    let s = s.clamped();
    check_available(s.kind, reg)?;
    let mut project = Project::new(s.kind.label());
    project.world = s.world();
    let c = chain(&s);
    let columns = c.nodes.len() as f32;
    let g = &mut project.graph;
    let ids = add_chain(g, &c, [0.0, 0.0]);
    let end = *ids.last().ok_or("The chain is empty.")?;
    let out_x = (columns + 1.0) * NODE_STEP_X;
    let height_out = g.add_node(output_node("height", "height", [out_x, 0.0]));
    connect(g, end, Chain::HEIGHT_OUT, height_out, "height");
    let mut frames = vec![
        (1, GENERATE_FRAME, ids.clone()),
        (3, "Outputs", vec![height_out]),
    ];
    let mut gen_ids = GenIds {
        chain: ids.clone(),
        palette_map: None,
        height_out,
        colour_out: None,
    };
    if reg.spec(PALETTE_MAP_TYPE).is_some() {
        let mut pm = colour_node(s.kind);
        pm.pos = [columns * NODE_STEP_X, ROW_STEP_Y];
        let pm = g.add_node(pm);
        let colour_out = g.add_node(output_node("color", "colour", [out_x, ROW_STEP_Y]));
        connect(g, end, Chain::HEIGHT_OUT, pm, "value");
        connect(g, pm, "color", colour_out, "color");
        frames.insert(1, (2, "Colour", vec![pm]));
        frames[2].2.push(colour_out);
        gen_ids.palette_map = Some(pm);
        gen_ids.colour_out = Some(colour_out);
    }
    let frames: Vec<FrameDoc> = frames
        .into_iter()
        .map(|(id, title, nodes)| FrameDoc {
            id,
            title: title.to_string(),
            rect: frame_rect(g, &nodes),
            nodes,
        })
        .collect();
    if let Ok(v) = serde_json::to_value(&frames) {
        project.settings.insert(FRAMES_SETTING.to_string(), v);
    }
    let record = Generated {
        kind: s.kind,
        seed: s.seed,
        nodes: ids,
    };
    if let Some(v) = records_with(&project, &record) {
        project.settings.insert(GENERATED_SETTING.to_string(), v);
    }
    Ok((project, gen_ids))
}

/// What a generation into an open document does.
#[derive(Debug)]
pub struct ReplacePlan {
    pub tx: Transaction,
    /// The chain's nodes, first to last, once the transaction is applied.
    pub chain: Vec<NodeId>,
    /// The Import node's wires that have no counterpart on the chain and go (its Mask and
    /// Color): the caller tells the user.
    pub dropped: Vec<Edge>,
}

/// Put a generated chain where the Import node `import` is: the chain's last node takes the
/// Import node's place on the canvas and every wire of its Height, and the Import node is
/// removed. The world takes the sheet's size and height ([`GenSettings::applied_to`]). One
/// undo step ([`UNDO_LABEL`]); undo brings the Import node and its wires back. Plan and apply
/// it in the same frame: the new node ids follow the graph as it is now.
///
/// The Import node is removed rather than bypassed: an Import node without a file only shows
/// an error, and a bypassed one would still sit in the chain and confuse the next reader. Its
/// Mask (the image's coverage) and Color have no counterpart in a height chain, so their wires
/// go and are listed in [`ReplacePlan::dropped`]. Only an Import node can be replaced; whether
/// its file is usable is the caller's check (it needs the file system).
pub fn replace_plan(
    project: &Project,
    reg: &Registry,
    import: NodeId,
    s: &GenSettings,
) -> Result<ReplacePlan, String> {
    let s = s.clamped();
    check_available(s.kind, reg)?;
    let g = &project.graph;
    let import_doc = g
        .nodes
        .get(&import)
        .ok_or("The Import node is not in the document.")?;
    if import_doc.type_id != IMPORT_TYPE {
        return Err("only an Import node can be replaced with a generated heightmap.".into());
    }
    let c = chain(&s);
    let columns = c.nodes.len() as f32;
    let origin = [
        import_doc.pos[0] - (columns - 1.0) * NODE_STEP_X,
        import_doc.pos[1],
    ];
    let mut work = g.clone();
    let mut tx = Transaction::new(UNDO_LABEL);
    let (moved, dropped): (Vec<Edge>, Vec<Edge>) = g
        .edges
        .iter()
        .filter(|e| e.from.node == import)
        .cloned()
        .partition(|e| e.from.port == Chain::HEIGHT_OUT);
    tx.push(Edit::RemoveNode { id: import });
    let _ = work.remove_node(import);
    let mut ids = Vec::with_capacity(c.nodes.len());
    for mut node in c.nodes.iter().cloned() {
        node.pos = [origin[0] + node.pos[0], origin[1] + node.pos[1]];
        let id = NodeId(work.next_id);
        let _ = work.insert_node(id, node.clone());
        tx.push(Edit::AddNode { id, node });
        ids.push(id);
    }
    let wire = |work: &mut GraphDoc, tx: &mut Transaction, e: Edge| {
        if work.connect(e.clone()).is_ok() {
            tx.push(Edit::Connect(e));
        }
    };
    for (from, out, to, input) in &c.wires {
        let e = Edge {
            from: PortRef::new(ids[*from], out),
            to: PortRef::new(ids[*to], input),
            slot: 0,
        };
        wire(&mut work, &mut tx, e);
    }
    let end = *ids.last().ok_or("The chain is empty.")?;
    for e in moved {
        let e = Edge {
            from: PortRef::new(end, Chain::HEIGHT_OUT),
            ..e
        };
        wire(&mut work, &mut tx, e);
    }
    let writes_height = work
        .edges
        .iter()
        .any(|e| e.from.node == end && is_height_output(&work, &e.to));
    if !writes_height && let Some(out) = crate::import::free_height_output(&work) {
        let e = Edge {
            from: PortRef::new(end, Chain::HEIGHT_OUT),
            to: PortRef::new(out, "height"),
            slot: 0,
        };
        wire(&mut work, &mut tx, e);
    }
    tx.push(Edit::SetWorld(s.applied_to(&project.world)));
    let record = Generated {
        kind: s.kind,
        seed: s.seed,
        nodes: ids.clone(),
    };
    tx.push(Edit::SetSetting {
        key: GENERATED_SETTING.to_string(),
        value: records_with(project, &record),
    });
    if let Some(frames) = frames_with_chain(project, import, &ids, &work) {
        tx.push(frames);
    }
    Ok(ReplacePlan {
        tx,
        chain: ids,
        dropped,
    })
}

/// A new seed for the generated chain `record` of `project`: the seed of every chain node and
/// the record, one undo step ([`RESEED_LABEL`]). The other chains keep theirs.
///
/// The new kinds also take values other than the node seeds from the seed (the turn of
/// Continent's, Archipelago's and Atoll's outline, the side of Continent's range). Such a value
/// moves to the new seed's value too, unless the user has changed it, so that "<Kind>, seed
/// <n>" is the terrain the sheet makes for that seed on this world. The kinds of M4 keep their
/// New seed of M4 (only the node seeds; Island keeps its turn).
pub fn reseed(project: &Project, record: &Generated, seed: u64) -> Transaction {
    let seed = seed % SEED_LIMIT;
    let mut tx = Transaction::new(RESEED_LABEL);
    let made = GenSettings::for_world(record.kind, &project.world, record.seed);
    let old = chain(&made);
    let new = chain(&GenSettings { seed, ..made });
    let follows_seed = !GenKind::ALL[..M4_KINDS].contains(&record.kind);
    for (i, n) in record.nodes.iter().enumerate() {
        tx.push(Edit::SetParam {
            node: *n,
            param: "seed".into(),
            value: Some(ParamValue::Seed(node_seed(seed, i))),
        });
        if !follows_seed {
            continue;
        }
        let (Some(doc), Some(old), Some(new)) = (
            project.graph.nodes.get(n),
            old.nodes.get(i),
            new.nodes.get(i),
        ) else {
            continue;
        };
        if doc.type_id != old.type_id {
            continue;
        }
        for (id, value) in new.params.iter() {
            let before = old.params.get(id);
            if id != "seed" && before != Some(value) && doc.params.get(id) == before {
                tx.push(Edit::SetParam {
                    node: *n,
                    param: id.to_string(),
                    value: Some(value.clone()),
                });
            }
        }
    }
    let record = Generated {
        seed,
        ..record.clone()
    };
    tx.push(Edit::SetSetting {
        key: GENERATED_SETTING.to_string(),
        value: records_with(project, &record),
    });
    tx
}

/// The height a saved heightmap writes: what the height Output fed by the generated chain
/// receives (the chain and any Refine nodes after it), else the chain's own height.
pub fn save_target(g: &GraphDoc, reg: &Registry, record: &Generated) -> Option<PortRef> {
    let end = record.end()?;
    let last = crate::refine::chain(g, reg, end)
        .last()
        .copied()
        .unwrap_or(end);
    let source = g
        .edges
        .iter()
        .find(|e| e.from.node == last && is_height_output(g, &e.to))
        .map(|e| e.from.clone());
    source.or_else(|| Some(PortRef::new(last, Chain::HEIGHT_OUT)))
}

/// The pixel grid of a saved heightmap: the pixels across the world's width (the evaluation
/// grid, [`WorldInfo::grid_region`]) and the pixel size in metres. The pixel is the Import
/// command's default ([`DEFAULT_PIXEL_M`]), doubled until the longer edge has at most
/// [`MAX_SAVE_PX`] pixels, and then fitted to the width. The pixel size goes into the
/// [`ImageSidecar`], so the import gives the same world for any size and shape (exact when the
/// depth is a whole number of pixels, else within one pixel); at 8 m the file gives it even
/// without the sidecar.
pub fn save_grid(world: &WorldInfo) -> (u32, f64) {
    let size = world.rect.size();
    let mut pixel_m = DEFAULT_PIXEL_M;
    while size.x.max(size.y) / pixel_m > f64::from(MAX_SAVE_PX) {
        pixel_m *= 2.0;
    }
    let across = (size.x / pixel_m).round().max(1.0);
    (across as u32, size.x / across)
}

/// The default file name of a saved heightmap.
pub fn save_name(record: &Generated) -> String {
    format!("{}-{}.png", record.kind.id().replace('_', "-"), record.seed)
}

/// What [`save_heightmap`] wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    pub size_px: [u32; 2],
    /// Metres per pixel (in the sidecar).
    pub pixel_m: f64,
    /// The world height range the 16-bit values map to (0 is Low, 65535 is High; in the
    /// sidecar).
    pub range_m: [f32; 2],
}

/// A height evaluated on a worker thread (the sheet's thumbnail, Save as heightmap).
pub struct HeightJob<T> {
    rx: Receiver<Result<T, String>>,
    cancel: CancelToken,
}

impl<T> std::fmt::Debug for HeightJob<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HeightJob")
    }
}

impl<T> HeightJob<T> {
    /// The result once it is there (never waits).
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the job stopped".into())),
        }
    }

    /// Wait for the result (tests; never on the UI thread).
    pub fn wait(&self, timeout: std::time::Duration) -> Option<Result<T, String>> {
        self.rx.recv_timeout(timeout).ok()
    }

    /// Stop the evaluation.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl<T> Drop for HeightJob<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Evaluate `target` of `snap` on a `res` pixel grid of the world of `opts` and hand the field
/// to `finish`, on a worker thread.
pub fn evaluate_height<T: Send + 'static>(
    engine: &Arc<Engine>,
    snap: GraphSnapshot,
    target: PortRef,
    res: u32,
    opts: EvalOpts,
    finish: impl FnOnce(&Field) -> Result<T, String> + Send + 'static,
) -> Result<HeightJob<T>, String> {
    let engine = engine.clone();
    spawn_job(move |token| {
        let field = evaluate_field(&engine, &snap, &target, res, &opts, token)?;
        finish(&field)
    })
}

/// The field `target` of `snap` on a `res` pixel grid of the world of `opts`.
pub(crate) fn evaluate_field(
    engine: &Engine,
    snap: &GraphSnapshot,
    target: &PortRef,
    res: u32,
    opts: &EvalOpts,
    token: &CancelToken,
) -> Result<Arc<Field>, String> {
    engine
        .evaluate(snap, target, opts.world.grid_region(res), opts, token)
        .map_err(|e| e.to_string())?
        .as_field()
        .cloned()
        .ok_or_else(|| "the height is not a field".to_string())
}

/// Run `work` on a worker thread. Dropping the job cancels its token.
pub(crate) fn spawn_job<T: Send + 'static>(
    work: impl FnOnce(&CancelToken) -> Result<T, String> + Send + 'static,
) -> Result<HeightJob<T>, String> {
    let (tx, rx) = bounded(1);
    let cancel = CancelToken::new();
    let token = cancel.clone();
    let work = move || {
        let _ = tx.send(work(&token));
    };
    std::thread::Builder::new()
        .name(JOB_THREAD.into())
        .spawn(work)
        .map_err(|e| format!("cannot start the evaluation: {e}"))?;
    Ok(HeightJob { rx, cancel })
}

/// Write the height `target` of `project` as a 16-bit grey PNG at `path` on a worker thread:
/// the [`save_grid`] pixels, the world height range mapped to 0 .. 65535 (the encoding of the
/// CLI's PNG export with the World range), written atomically at the final quality. The
/// [`ImageSidecar`] next to it records the range and the pixel size.
pub fn save_heightmap(
    engine: &Arc<Engine>,
    snap: GraphSnapshot,
    target: PortRef,
    mut opts: EvalOpts,
    path: &Path,
) -> Result<HeightJob<Saved>, String> {
    opts.quality = Quality::Final;
    let (res, pixel_m) = save_grid(&opts.world);
    let (lo, hi) = opts.world.height_range;
    let path = path.to_path_buf();
    let sidecar = ImageSidecar {
        min: f64::from(lo),
        max: f64::from(hi),
        px_m: Some(pixel_m),
    };
    evaluate_height(engine, snap, target, res, opts, move |f| {
        let bytes = encode_field(
            f,
            FieldEncoding::Png16 {
                norm: Norm::new(lo, hi),
            },
        )
        .map_err(|e| e.to_string())?;
        write_atomic(&path, &bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        sidecar.write(&path)?;
        Ok(Saved {
            path,
            size_px: [f.w(), f.h()],
            pixel_m,
            range_m: [lo, hi],
        })
    })
}

/// The graph of `s` and the port its height comes from (the sheet's thumbnail evaluates it).
pub fn preview_graph(s: &GenSettings, reg: &Registry) -> Result<(Project, PortRef), String> {
    let (project, ids) = starter(s, reg)?;
    let end = *ids.chain.last().ok_or("The chain is empty.")?;
    Ok((project, PortRef::new(end, Chain::HEIGHT_OUT)))
}

/// Grey values of a thumbnail: each height mapped to 0..255 within `range`, lit from the
/// north-west so the shape reads as relief (row-major, `f.w() * f.h()` bytes).
pub fn shaded_thumbnail(f: &Field, range: (f32, f32)) -> Vec<u8> {
    relief_grey(f, range)
        .into_iter()
        .map(|grey| (grey * 255.0).round() as u8)
        .collect()
}

/// RGB values of a thumbnail (row-major, 3 bytes a pixel): the land as the grey relief of
/// [`shaded_thumbnail`], the ground below `sea_level` in a blue-grey that gets darker with
/// depth and keeps the same relief shading, so a sea kind's coast reads at a glance.
pub fn shaded_thumbnail_rgb(f: &Field, range: (f32, f32), sea_level: f32) -> Vec<u8> {
    let span = (range.1 - range.0).max(f32::EPSILON);
    let data = f.data();
    let ch = usize::from(f.channels.max(1));
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut out = Vec::with_capacity(data.len() / ch * 3);
    for (i, grey) in relief_grey(f, range).into_iter().enumerate() {
        let v = data[i * ch];
        if v >= sea_level {
            out.extend([byte(grey); 3]);
            continue;
        }
        let deep = ((sea_level - v) / span / THUMB_SEA_DEPTH_SHARE).clamp(0.0, 1.0);
        let light = 0.7 + 0.6 * grey;
        for k in 0..3 {
            let colour = THUMB_SHALLOW_RGB[k] + (THUMB_DEEP_RGB[k] - THUMB_SHALLOW_RGB[k]) * deep;
            out.push(byte(colour * light));
        }
    }
    out
}

/// Grey of every pixel (0..1): the height within `range` plus the slope towards the light.
fn relief_grey(f: &Field, range: (f32, f32)) -> Vec<f32> {
    let (w, h) = (f.w() as usize, f.h() as usize);
    let data = f.data();
    let ch = usize::from(f.channels.max(1));
    let at = |x: usize, y: usize| data[(y.min(h - 1) * w + x.min(w - 1)) * ch];
    let span = (range.1 - range.0).max(f32::EPSILON);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let v = at(x, y);
            let level = ((v - range.0) / span).clamp(0.0, 1.0);
            // slope towards the light: the difference to the north-west neighbour, in units of
            // the height span per pixel (a steep face facing the light is brighter)
            let nw = at(x.saturating_sub(1), y.saturating_sub(1));
            let relief = ((v - nw) / span * THUMB_RELIEF).clamp(-0.5, 0.5);
            out.push((0.25 + 0.6 * level + relief).clamp(0.0, 1.0));
        }
    }
    out
}

/// Thumbnail sea colours (linear 0..1 RGB) near the coast and in deep water: a muted
/// blue-grey that sits with the grey land in light and dark themes.
const THUMB_SHALLOW_RGB: [f32; 3] = [0.36, 0.5, 0.6];
const THUMB_DEEP_RGB: [f32; 3] = [0.12, 0.2, 0.3];
/// Depth below the sea, as a share of the height span, at which a thumbnail's sea is darkest.
const THUMB_SEA_DEPTH_SHARE: f32 = 0.25;
/// Strength of the relief shading of a thumbnail (height span per pixel to grey).
const THUMB_RELIEF: f32 = 12.0;

fn check_available(kind: GenKind, reg: &Registry) -> Result<(), String> {
    match kind.node_types().iter().find(|t| reg.spec(t).is_none()) {
        Some(t) => Err(format!(
            "{}: the node `{t}` is not installed.",
            kind.label()
        )),
        None => Ok(()),
    }
}

fn add_chain(g: &mut GraphDoc, c: &Chain, origin: [f32; 2]) -> Vec<NodeId> {
    let ids: Vec<NodeId> = c
        .nodes
        .iter()
        .cloned()
        .map(|mut n| {
            n.pos = [origin[0] + n.pos[0], origin[1] + n.pos[1]];
            g.add_node(n)
        })
        .collect();
    for (from, out, to, input) in &c.wires {
        connect(g, ids[*from], out, ids[*to], input);
    }
    ids
}

fn connect(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str) {
    let e = Edge {
        from: PortRef::new(from, out),
        to: PortRef::new(to, input),
        slot: 0,
    };
    // the nodes are fresh and the wires form no loop, so this cannot fail
    let _ = g.connect(e);
}

fn is_height_output(g: &GraphDoc, to: &PortRef) -> bool {
    to.port == "height"
        && g.nodes
            .get(&to.node)
            .is_some_and(|n| n.type_id == OUTPUT_TYPE && writes(n, "height"))
}

/// The frames with the chain in place of the Import node (in its frame, retitled
/// [`GENERATE_FRAME`] when that frame held only the Import node).
fn frames_with_chain(
    project: &Project,
    import: NodeId,
    chain: &[NodeId],
    work: &GraphDoc,
) -> Option<Edit> {
    let mut frames = crate::refine::frames_of(&project.settings);
    let f = frames.iter_mut().find(|f| f.nodes.contains(&import))?;
    f.nodes.retain(|n| *n != import);
    if f.nodes.is_empty() {
        f.title = GENERATE_FRAME.to_string();
    }
    f.nodes.extend_from_slice(chain);
    f.rect = frame_rect(work, &f.nodes);
    let value = serde_json::to_value(&frames).ok()?;
    Some(Edit::SetSetting {
        key: FRAMES_SETTING.to_string(),
        value: Some(value),
    })
}

/// `n` with a short note for the reader of the graph.
fn noted(mut n: NodeDoc, text: &str) -> NodeDoc {
    n.note = Some(text.to_string());
    n
}

fn node(type_id: &str, values: Params) -> NodeDoc {
    let mut n = NodeDoc::new(type_id);
    n.params = values;
    n
}

/// A Noise node: `kind`, Period, Amplitude and Base in metres, Roughness 0..1, 8 octaves.
fn noise(kind: &str, period_m: f64, amplitude_m: f64, base_m: f64, roughness: f64) -> NodeDoc {
    let mut p = Params::new();
    p.set("kind", ParamValue::Enum(kind.into()));
    p.set("period", ParamValue::Float(period_m));
    p.set("octaves", ParamValue::Int(8));
    p.set("roughness", ParamValue::Float(roughness));
    p.set("amplitude", ParamValue::Float(amplitude_m));
    p.set("base", ParamValue::Float(base_m));
    node(NOISE_TYPE, p)
}

/// A Landform of `kind` with a footprint radius and a height in metres (added on its base).
fn landform(kind: &str, size_m: f64, height_m: f64) -> NodeDoc {
    let mut p = Params::new();
    p.set("kind", ParamValue::Enum(kind.into()));
    p.set("size", ParamValue::Float(size_m));
    p.set("height", ParamValue::Float(height_m));
    node(LANDFORM_TYPE, p)
}

/// The Landform of Mountains: a Range across most of the world, turned off the axes like the
/// Mountain Range template, with summits near the top of the height range and sharp crests,
/// so the Palette Map puts rock and snow on them.
fn mountain_range(edge_m: f64, high_m: f64) -> NodeDoc {
    let mut n = landform(
        "range",
        MOUNTAIN_SIZE_SHARE * edge_m,
        MOUNTAIN_HEIGHT_SHARE * high_m,
    );
    n.params.set(
        "placement",
        ParamValue::Transform2D(Transform2D {
            rotate_deg: MOUNTAIN_TURN_DEG,
            scale: MOUNTAIN_STRETCH,
            ..Transform2D::default()
        }),
    );
    n.params
        .set("ridge_sharpness", ParamValue::Float(MOUNTAIN_SHARPNESS));
    n.params
        .set("roughness", ParamValue::Float(MOUNTAIN_ROUGHNESS));
    n.params
        .set("detail_scale", ParamValue::Float(0.15 * edge_m));
    n
}

/// The Landform of Island: an Isle with a ragged, warped outline that is longer than it is
/// wide and turned by the seed, so that New seed gives another coast and not the same round
/// blob.
fn island(edge_m: f64, high_m: f64, seed: u64) -> NodeDoc {
    let mut n = landform("isle", 0.3 * edge_m, 0.85 * high_m);
    n.params.set(
        "placement",
        ParamValue::Transform2D(Transform2D {
            rotate_deg: seed_turn_deg(seed),
            scale: ISLAND_STRETCH,
            ..Transform2D::default()
        }),
    );
    n.params.set("irregularity", ParamValue::Float(0.6));
    n.params
        .set("irregularity_scale", ParamValue::Float(0.12 * edge_m));
    n.params
        .set("warp_amount", ParamValue::Float(0.06 * edge_m));
    n.params.set("warp_scale", ParamValue::Float(0.25 * edge_m));
    n
}

/// The turn of a seed's outline, in degrees: one of [`ISLAND_TURNS`] steps over half a turn,
/// so New seed also gives another orientation.
fn seed_turn_deg(seed: u64) -> f64 {
    (next_seed(seed) % ISLAND_TURNS) as f64 * (180.0 / ISLAND_TURNS as f64)
}

/// Set float parameters of `n` by id.
fn set_floats(n: &mut NodeDoc, values: &[(&str, f64)]) {
    for (id, v) in values {
        n.params.set(*id, ParamValue::Float(*v));
    }
}

/// The Landform of Continent: a large Isle with a plateau profile (a steep coast, then flat
/// lowlands inside), a ragged, warped coast and the seed's turn.
fn continent(edge_m: f64, high_m: f64, seed: u64) -> NodeDoc {
    let mut n = landform("isle", 0.33 * edge_m, 0.22 * high_m);
    n.params.set(
        "placement",
        ParamValue::Transform2D(Transform2D {
            rotate_deg: seed_turn_deg(seed),
            scale: CONTINENT_STRETCH,
            ..Transform2D::default()
        }),
    );
    n.params.set("profile", ParamValue::Enum("plateau".into()));
    n.params.set("warp_octaves", ParamValue::Int(3));
    set_floats(
        &mut n,
        &[
            ("irregularity", 0.75),
            ("irregularity_scale", 0.1 * edge_m),
            ("warp_amount", 0.1 * edge_m),
            ("warp_scale", 0.3 * edge_m),
            ("roughness", 0.45),
            ("detail_scale", 0.08 * edge_m),
        ],
    );
    n
}

/// The Landform of Continent's mountains: a Range turned a little off the continent's long
/// axis and moved to one side of it (which side follows the seed).
fn continent_range(edge_m: f64, high_m: f64, seed: u64) -> NodeDoc {
    let mut n = landform("range", 0.17 * edge_m, high_m);
    let axis_deg = seed_turn_deg(seed);
    let side = if next_seed(next_seed(seed)).is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    // across the continent's long axis: the axis direction turned by a quarter turn
    let (sin, cos) = fmath::sin_cos64(fmath::to_radians64(axis_deg));
    let offset = side * RANGE_OFFSET_SHARE * edge_m;
    n.params.set(
        "placement",
        ParamValue::Transform2D(Transform2D {
            translate: [-sin * offset, cos * offset],
            rotate_deg: axis_deg + RANGE_TURN_DEG,
            scale: [1.0, 1.0],
        }),
    );
    set_floats(
        &mut n,
        &[
            ("ridge_sharpness", 0.7),
            ("roughness", 0.65),
            ("detail_scale", 0.1 * edge_m),
        ],
    );
    n
}

/// The Landform of Archipelago: a low, wide Dome added on the noise, ragged and warped, so
/// the islands are many in the middle and few towards the edges.
fn archipelago_dome(edge_m: f64, high_m: f64, seed: u64) -> NodeDoc {
    let mut n = landform("dome", 0.45 * edge_m, ARCHIPELAGO_DOME_SHARE * high_m);
    n.params.set(
        "placement",
        ParamValue::Transform2D(Transform2D {
            rotate_deg: seed_turn_deg(seed),
            scale: [1.2, 0.9],
            ..Transform2D::default()
        }),
    );
    n.params.set("mode", ParamValue::Enum("add".into()));
    set_floats(
        &mut n,
        &[
            ("irregularity", 0.5),
            ("irregularity_scale", 0.15 * edge_m),
            ("warp_amount", 0.08 * edge_m),
            ("warp_scale", 0.3 * edge_m),
            ("skirt", 0.1 * edge_m),
            ("roughness", 0.3),
            ("detail_scale", 0.1 * edge_m),
        ],
    );
    n
}

/// The Landform of Atoll: an Isle with the ring profile [`ATOLL_PROFILE`]; its ridged detail
/// breaks the low rim into islets.
fn atoll(edge_m: f64, high_m: f64, seed: u64) -> NodeDoc {
    let mut n = landform("isle", 0.28 * edge_m, ATOLL_HEIGHT_SHARE * high_m);
    n.params.set(
        "placement",
        ParamValue::Transform2D(Transform2D {
            rotate_deg: seed_turn_deg(seed),
            scale: ATOLL_STRETCH,
            ..Transform2D::default()
        }),
    );
    n.params.set("profile", ParamValue::Enum("custom".into()));
    n.params
        .set("profile_curve", ParamValue::Curve1D(ATOLL_PROFILE.to_vec()));
    set_floats(
        &mut n,
        &[
            ("irregularity", 0.3),
            ("irregularity_scale", 0.06 * edge_m),
            ("warp_amount", 0.03 * edge_m),
            ("warp_scale", 0.2 * edge_m),
            ("roughness", 0.35),
            ("ridge_sharpness", 0.3),
            ("detail_scale", 0.03 * edge_m),
        ],
    );
    n
}

/// A Seamless Tile in `mode` with a border band of `border_percent` of the world side.
fn seamless_tile(mode: &str, border_percent: f64) -> NodeDoc {
    let mut p = Params::new();
    p.set("mode", ParamValue::Enum(mode.into()));
    p.set("border", ParamValue::Float(border_percent));
    node(SEAMLESS_TILE_TYPE, p)
}

/// A Remap of 0 .. `in_max_m` to 0 .. `out_max_m` through `curve`, clamped.
fn remap(in_max_m: f64, out_max_m: f64, curve: Vec<[f32; 2]>) -> NodeDoc {
    let mut p = Params::new();
    p.set("in_min", ParamValue::Float(0.0));
    p.set("in_max", ParamValue::Float(in_max_m));
    p.set("out_min", ParamValue::Float(0.0));
    p.set("out_max", ParamValue::Float(out_max_m));
    p.set("curve", ParamValue::Curve1D(curve));
    p.set("clamp", ParamValue::Bool(true));
    node(REMAP_TYPE, p)
}

/// The land-and-sea curve of a Remap (input share, output share): deep floor, the foot of the
/// shelf, the shelf edge, the coast at (`coast_in`, `sea_out`), a flat coastal and inland
/// lowland (placed in shares of the land's raw span, so a high coast keeps room for mountains),
/// then steep highland up to (1, 1). Remap is monotone and the curve passes through
/// the coast point, so the sea level is exactly `sea_out` of the height and the land is where
/// the raw height is above `coast_in` of its top.
fn land_sea_curve(coast_in: f32, sea_out: f64) -> Vec<[f32; 2]> {
    let (c, s) = (coast_in, sea_out as f32);
    vec![
        [0.0, 0.0],
        [0.72 * c, 0.45 * s],
        [0.94 * c, 0.85 * s],
        [c, s],
        [c + 0.13 * (1.0 - c), s + 0.04],
        [c + 0.48 * (1.0 - c), s + 0.15],
        [1.0, 1.0],
    ]
}

/// The Sphere Noise of Equirectangular: Smooth noise on a sphere whose circumference is the
/// world width, from 0 to the height (its base is the middle of the range).
fn sphere_noise(width_m: f64, high_m: f64) -> NodeDoc {
    let mut p = Params::new();
    p.set("mode", ParamValue::Enum("fbm".into()));
    p.set("period", ParamValue::Float(EQUIRECT_PERIOD_SHARE * width_m));
    p.set("octaves", ParamValue::Int(8));
    p.set("gain", ParamValue::Float(0.55));
    p.set("lacunarity", ParamValue::Float(2.0));
    p.set("warp", ParamValue::Float(0.03 * width_m));
    p.set("amplitude", ParamValue::Float(high_m));
    p.set("base", ParamValue::Float(0.5 * high_m));
    node(SPHERE_NOISE_TYPE, p)
}

/// The Palette Map of a generated document: Natural colours over the world range (the Import
/// starter's), or for Dunes the Dune Field template's sand ramp over the lowest to highest
/// value, so the dunes read as sand and not as green ground.
fn colour_node(kind: GenKind) -> NodeDoc {
    if kind != GenKind::Dunes {
        return palette_map_node();
    }
    let stop = |pos: f32, color: [f32; 3]| GradientStop {
        pos,
        color: [color[0], color[1], color[2], 1.0],
    };
    let mut n = NodeDoc::new(PALETTE_MAP_TYPE);
    n.params.set("mode", ParamValue::Enum("gradient".into()));
    n.params.set(
        "colors",
        ParamValue::Gradient(GradientValue {
            stops: vec![
                stop(0.0, [0.55, 0.38, 0.22]),
                stop(0.5, [0.82, 0.64, 0.4]),
                stop(1.0, [0.95, 0.85, 0.65]),
            ],
        }),
    );
    noted(n, "Sand colours from dark troughs to bright crests.")
}

/// A Wind Sand node with a sand depth in metres (the Dune Field template's 300 iterations).
fn wind_sand(sand_depth_m: f64) -> NodeDoc {
    let mut p = Params::new();
    p.set("sand_depth", ParamValue::Float(sand_depth_m));
    p.set("iterations", ParamValue::Int(300));
    node(WIND_SAND_TYPE, p)
}

#[cfg(test)]
mod tests;
