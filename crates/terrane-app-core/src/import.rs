//! The "Import heightmap" command without egui (M4 guide design, part A): where an import goes
//! ([`ImportInto`]), the defaults read from the file ([`defaults`]), the starter document a
//! new import makes ([`starter`]), the transaction that adds an import to an open document
//! ([`add_plan`]) and the edits of the inspector's "Import settings" ([`set_pixel_size`],
//! [`set_heights`]).
//!
//! The starter document is built like the Imported Heightmap template (same frame titles, Output
//! names `height` and `colour`, Palette Map in Natural mode with the World range) but without
//! the erosion and water stages: the user adds those with the Refine chips ([`crate::refine`]).
//! The file facts come from the Import pack, plus the world sidecar of a height image
//! ([`ImageSidecar`]) ([`probe_file`]), read once on an IO thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use terrane_core::eval::threads::IoTicket;
use terrane_core::graph::{GraphDoc, NodeDoc, NodeId};
use terrane_core::io::raw::sidecar_path;
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::project::resources::write_atomic;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;

pub use terrane_pack_import::import::{EIGHT_BIT_NOTICE, FileKind, STRETCHED_NOTICE};
pub use terrane_pack_import::probe::{
    FileFacts, IMAGE_EXTENSIONS, MESH_EXTENSIONS, SidecarWorld, is_importable,
};

use crate::edits::{Edit, FrameDoc, Transaction};
use crate::refine::{CARD_H, FRAMES_SETTING, NODE_STEP_X, Planner, ROW_STEP_Y, frame_rect};
use crate::state::AppState;

/// Type id of the Import node.
pub const IMPORT_TYPE: &str = "import.import";
/// Type id of the Output node.
pub const OUTPUT_TYPE: &str = "basic.output";
/// Type id of the Palette Map node.
pub const PALETTE_MAP_TYPE: &str = "color.palette_map";

/// Metres per pixel when the file does not say: the pixel size the docs and benches use.
pub const DEFAULT_PIXEL_M: f64 = 8.0;
/// Smallest and largest world edge of a starter document, in metres (a tiny image still makes
/// a terrain worth looking at; a huge one stays within the world limits of the previews).
pub const WORLD_EDGE_RANGE_M: (f64, f64) = (1024.0, 65536.0);
/// World edge of a starter document made from a mesh, in metres (the template's world).
pub const MESH_WORLD_M: f64 = 8192.0;
/// High of a non-float file as a share of the longer world edge: the template's 800 m on 8 km.
pub const HIGH_SHARE_OF_EDGE: f64 = 0.10;
/// High is rounded to this many metres, so the field shows a plain number.
pub const HIGH_ROUND_M: f64 = 50.0;
/// Lowest and highest default High, in metres (flat plains and very high ranges both look
/// wrong as a first view).
pub const HIGH_RANGE_M: (f64, f64) = (200.0, 4000.0);
/// Smallest height span of the world, in metres (a flat float file still gets a range).
pub const MIN_SPAN_M: f64 = 1.0;

/// Document setting of a starter document: the id of the Import node whose Low and High also
/// set the world height range (the inspector's "Import settings" reads it).
pub const WORLD_FOLLOWS_SETTING: &str = "import.world_follows";

/// Where an import goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportInto {
    /// A new starter document.
    New,
    /// An Import node in the open document.
    Add,
    /// Ask with a sheet when the document is not empty.
    Ask,
}

impl ImportInto {
    /// Parse the `into` argument of `file.import_path` (`"new"`, `"add"`, `"ask"`).
    pub fn parse(s: &str) -> Option<ImportInto> {
        match s {
            "new" => Some(ImportInto::New),
            "add" => Some(ImportInto::Add),
            "ask" => Some(ImportInto::Ask),
            _ => None,
        }
    }

    /// The argument text.
    pub fn id(self) -> &'static str {
        match self {
            ImportInto::New => "new",
            ImportInto::Add => "add",
            ImportInto::Ask => "ask",
        }
    }
}

/// The world sidecar of a height image: `<file>.json` next to it, named like the sidecar of a
/// raw file and with the same keys: `min` and `max`, the heights in metres of the lowest and
/// highest sample value, and `px_m`, the pixel size. "Save as heightmap..." writes one next to
/// its 16-bit PNG, so that the file imports again with the same world and Low and High; a PNG
/// alone cannot say either.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageSidecar {
    pub min: f64,
    pub max: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub px_m: Option<f64>,
}

impl ImageSidecar {
    /// The sidecar of `image`, when there is a valid one (finite, `max` above `min`, a positive
    /// pixel size).
    pub fn read(image: &Path) -> Option<ImageSidecar> {
        let bytes = std::fs::read(sidecar_path(image)).ok()?;
        let s: ImageSidecar = serde_json::from_slice(&bytes).ok()?;
        let px_ok = s.px_m.is_none_or(|p| p.is_finite() && p > 0.0);
        (s.min.is_finite() && s.max.is_finite() && s.max > s.min && px_ok).then_some(s)
    }

    /// Write the sidecar of `image` (atomically).
    pub fn write(&self, image: &Path) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let path = sidecar_path(image);
        write_atomic(&path, &json).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
}

/// The facts of the file at `path` ([`terrane_pack_import::probe::probe_file`]) with the world
/// of its [`ImageSidecar`], for an integer image that has one.
pub fn probe_file(path: &Path) -> Result<FileFacts, String> {
    let mut facts = terrane_pack_import::probe::probe_file(path)?;
    let integer_image = facts.kind == FileKind::Image && facts.float_range_m.is_none();
    if integer_image
        && facts.sidecar.is_none()
        && let Some(s) = ImageSidecar::read(path)
    {
        facts.sidecar = Some(SidecarWorld {
            px_m: s.px_m,
            height_range_m: [s.min, s.max],
        });
    }
    Ok(facts)
}

/// The values an import starts with, read from the file's facts.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportDefaults {
    /// Metres per pixel.
    pub pixel_m: f64,
    /// World width and depth in metres.
    pub world_size_m: [f64; 2],
    /// Import Low and High in metres (also the world height range of a starter document).
    pub low_m: f64,
    pub high_m: f64,
    /// The file stores heights in metres (Levels = "Values are metres").
    pub values_are_metres: bool,
}

/// The defaults for a file (the table of design section A.4).
pub fn defaults(facts: &FileFacts) -> ImportDefaults {
    let sidecar_px = facts.sidecar.as_ref().and_then(|s| s.px_m);
    let pixel_m = sidecar_px.unwrap_or(DEFAULT_PIXEL_M);
    let world_size_m = if facts.kind == FileKind::Mesh || facts.size_px[0] == 0 {
        [MESH_WORLD_M; 2]
    } else {
        world_size_for(facts.size_px, pixel_m)
    };
    let (low_m, high_m, values_are_metres) = match (&facts.float_range_m, &facts.sidecar) {
        (Some([lo, hi]), _) => (*lo, hi.max(lo + MIN_SPAN_M), true),
        (None, Some(s)) => {
            let [lo, hi] = s.height_range_m;
            (lo, hi.max(lo + MIN_SPAN_M), false)
        }
        (None, None) => (0.0, default_high(world_size_m), false),
    };
    ImportDefaults {
        pixel_m,
        world_size_m,
        low_m,
        high_m,
        values_are_metres,
    }
}

/// World size of an image: pixels times the pixel size, the aspect kept and each edge clamped
/// to [`WORLD_EDGE_RANGE_M`].
pub fn world_size_for(size_px: [u32; 2], pixel_m: f64) -> [f64; 2] {
    let (lo, hi) = WORLD_EDGE_RANGE_M;
    let raw = [
        f64::from(size_px[0].max(1)) * pixel_m,
        f64::from(size_px[1].max(1)) * pixel_m,
    ];
    let long = raw[0].max(raw[1]);
    let short = raw[0].min(raw[1]);
    // scale so the long edge fits and the short edge reaches the minimum where it can
    let scale = if long > hi {
        hi / long
    } else if short < lo {
        (lo / short).min(hi / long)
    } else {
        1.0
    };
    [
        (raw[0] * scale).clamp(lo, hi),
        (raw[1] * scale).clamp(lo, hi),
    ]
}

/// The default High of a non-float file: [`HIGH_SHARE_OF_EDGE`] of the longer world edge,
/// rounded to [`HIGH_ROUND_M`] and clamped to [`HIGH_RANGE_M`].
pub fn default_high(world_size_m: [f64; 2]) -> f64 {
    let long = world_size_m[0].max(world_size_m[1]);
    let rounded = (long * HIGH_SHARE_OF_EDGE / HIGH_ROUND_M).round() * HIGH_ROUND_M;
    rounded.clamp(HIGH_RANGE_M.0, HIGH_RANGE_M.1)
}

/// The document name of an import: the file stem ("alps-16bit").
pub fn name_for(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Untitled".to_string())
}

/// The ids of the nodes of a starter document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarterIds {
    pub import: NodeId,
    pub palette_map: Option<NodeId>,
    pub height_out: NodeId,
    pub colour_out: Option<NodeId>,
}

/// The starter document of "New document": Import, Palette Map (Natural, World range) and the
/// height and colour Outputs, in the Imported Heightmap template's frames. A missing Palette
/// Map (colour pack not installed) leaves out the colour branch.
pub fn starter(path: &Path, facts: &FileFacts, reg: &Registry) -> (Project, StarterIds) {
    let d = defaults(facts);
    let mut project = Project::new(&name_for(path));
    project.world = starter_world(&d);
    let g = &mut project.graph;
    let mut import = NodeDoc::new(IMPORT_TYPE);
    import.params = import_params(path, &d);
    let import = g.add_node(import);
    let height_out = g.add_node(output_node("height", "height", [2.0 * NODE_STEP_X, 0.0]));
    connect(g, import, "height", height_out, "height");
    let mut ids = StarterIds {
        import,
        palette_map: None,
        height_out,
        colour_out: None,
    };
    let mut frames = vec![
        (1, "Import", vec![import]),
        (4, "Outputs", vec![height_out]),
    ];
    if reg.spec(PALETTE_MAP_TYPE).is_some() {
        let mut pm = palette_map_node();
        pm.pos = [NODE_STEP_X, ROW_STEP_Y];
        let pm = g.add_node(pm);
        let colour_out = g.add_node(output_node(
            "color",
            "colour",
            [2.0 * NODE_STEP_X, ROW_STEP_Y],
        ));
        connect(g, import, "height", pm, "value");
        connect(g, pm, "color", colour_out, "color");
        ids.palette_map = Some(pm);
        ids.colour_out = Some(colour_out);
        frames.insert(1, (3, "Colour", vec![pm]));
        frames[2].2.push(colour_out);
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
    project
        .settings
        .insert(WORLD_FOLLOWS_SETTING.to_string(), Value::from(import.0));
    (project, ids)
}

/// The world of a starter document: the defaults' size at the origin, heights Low to High and
/// the sea at Low (no water until the user asks for it).
fn starter_world(d: &ImportDefaults) -> WorldInfo {
    let mut w = WorldInfo::default();
    w.rect.min = glam::DVec2::ZERO;
    w.rect.max = glam::DVec2::new(d.world_size_m[0], d.world_size_m[1]);
    w.height_range = (d.low_m as f32, d.high_m as f32);
    w.sea_level = d.low_m as f32;
    w
}

/// The parameters an import sets: the file, Low and High (only where they differ from the
/// node's defaults is left to the normaliser) and Levels for float files.
pub fn import_params(path: &Path, d: &ImportDefaults) -> terrane_core::params::Params {
    let mut p = terrane_core::params::Params::new();
    p.set("file", ParamValue::FilePath(path.display().to_string()));
    p.set("low", ParamValue::Float(d.low_m));
    p.set("high", ParamValue::Float(d.high_m));
    if d.values_are_metres {
        p.set("levels", ParamValue::Enum("metres".into()));
    }
    p
}

/// A Palette Map in Natural mode with the range Land heights (as in the template).
pub fn palette_map_node() -> NodeDoc {
    let mut n = NodeDoc::new(PALETTE_MAP_TYPE);
    n.params.set("mode", ParamValue::Enum("natural".into()));
    n.params.set("range", ParamValue::Enum("land".into()));
    n
}

/// An Output that writes `port` under `name` (colour Outputs write 8 bits, as in the template).
pub fn output_node(port: &str, name: &str, pos: [f32; 2]) -> NodeDoc {
    let mut n = NodeDoc::new(OUTPUT_TYPE);
    n.params.set("port", ParamValue::Enum(port.into()));
    n.params.set("name", ParamValue::Text(name.into()));
    if port == "color" {
        n.params.set("depth", ParamValue::Enum("u8".into()));
    }
    n.pos = pos;
    n
}

fn connect(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str) {
    let e = terrane_core::graph::Edge {
        from: terrane_core::graph::PortRef::new(from, out),
        to: terrane_core::graph::PortRef::new(to, input),
        slot: 0,
    };
    // the starter's nodes are fresh and its wires form no loop, so this cannot fail
    let _ = g.connect(e);
}

/// What "Add to this document" does: one transaction and the new nodes.
#[derive(Debug)]
pub struct AddPlan {
    pub tx: Transaction,
    pub import: NodeId,
    /// The height Output the import feeds (a free one, or a new one).
    pub output: NodeId,
}

/// Add an import of `path` to `graph`: an Import node right of the other nodes, wired to a free
/// height Output, else to a new Output (port height, name height). Low and High take the
/// document's height range, so the image spans the world's heights; float files and files
/// with a world sidecar keep their metres (the sidecar records the heights of the lowest and
/// highest sample). One transaction, labelled "Import <file name>".
pub fn add_plan(graph: &GraphDoc, world: &WorldInfo, path: &Path, facts: &FileFacts) -> AddPlan {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let mut d = defaults(facts);
    if !d.values_are_metres && facts.sidecar.is_none() {
        d.low_m = f64::from(world.height_range.0);
        d.high_m = f64::from(world.height_range.1).max(d.low_m + MIN_SPAN_M);
    }
    let mut plan = Planner::new(graph, format!("Import {file_name}"));
    let right = graph
        .nodes
        .values()
        .map(|n| n.pos[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom = graph
        .nodes
        .values()
        .map(|n| n.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let (x, y) = if right.is_finite() {
        (0.0, bottom + CARD_H + ROW_STEP_Y)
    } else {
        (0.0, 0.0)
    };
    let mut node = NodeDoc::new(IMPORT_TYPE);
    node.params = import_params(path, &d);
    node.pos = [x, y];
    let import = plan.add_node(node);
    let output = match free_height_output(&plan.graph) {
        Some(o) => o,
        None => plan.add_node(output_node("height", "height", [x + 2.0 * NODE_STEP_X, y])),
    };
    plan.connect(import, "height", output, "height");
    AddPlan {
        tx: plan.finish(),
        import,
        output,
    }
}

/// The first Output that writes heights and has nothing wired into its height input.
pub fn free_height_output(g: &GraphDoc) -> Option<NodeId> {
    g.nodes
        .iter()
        .filter(|(_, n)| n.type_id == OUTPUT_TYPE && writes(n, "height"))
        .map(|(id, _)| *id)
        .find(|id| {
            !g.edges
                .iter()
                .any(|e| e.to.node == *id && e.to.port == "height")
        })
}

/// True when an Output node writes `port` (its `port` parameter; height when unset).
pub fn writes(n: &NodeDoc, port: &str) -> bool {
    match n.params.get("port") {
        Some(ParamValue::Enum(p)) => p == port,
        _ => port == "height",
    }
}

/// The Import node whose Low and High also set the world height range (a starter document).
pub fn world_follows(project: &Project) -> Option<NodeId> {
    project
        .settings
        .get(WORLD_FOLLOWS_SETTING)
        .and_then(Value::as_u64)
        .map(NodeId)
}

/// "Pixel size" of Import settings: the world becomes `size_px * pixel_m`, origin kept.
pub fn set_pixel_size(world: &WorldInfo, size_px: [u32; 2], pixel_m: f64) -> Option<WorldInfo> {
    if !(pixel_m.is_finite() && pixel_m > 0.0) || size_px[0] == 0 || size_px[1] == 0 {
        return None;
    }
    let mut w = world.clone();
    w.rect.max = w.rect.min
        + glam::DVec2::new(
            f64::from(size_px[0]) * pixel_m,
            f64::from(size_px[1]) * pixel_m,
        );
    Some(w)
}

/// Low or High of Import settings as one transaction. When the world follows this node (a
/// starter document), the world height range becomes [Low, High] in the same undo step.
pub fn set_heights(project: &Project, node: NodeId, low_m: f64, high_m: f64) -> Transaction {
    let mut tx = Transaction::new("Set height range");
    tx.push(Edit::SetParam {
        node,
        param: "low".into(),
        value: Some(ParamValue::Float(low_m)),
    });
    tx.push(Edit::SetParam {
        node,
        param: "high".into(),
        value: Some(ParamValue::Float(high_m)),
    });
    if world_follows(project) == Some(node) {
        let mut w = project.world.clone();
        let lo = low_m.min(high_m);
        w.height_range = (lo as f32, (high_m.max(low_m).max(lo + MIN_SPAN_M)) as f32);
        tx.push(Edit::SetWorld(w));
    }
    tx
}

/// The pixel size a world has for a file (the world width over the image width).
pub fn pixel_size_of(world: &WorldInfo, size_px: [u32; 2]) -> Option<f64> {
    (size_px[0] > 0).then(|| world.rect.size().x / f64::from(size_px[0]))
}

/// Shared through `Extensions`: the Import node the inspector outlines right after an import
/// ("Check the size and height of the terrain."), until the user changes a field or selects
/// another node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportHighlight {
    node: Option<NodeId>,
    /// The Import node was the selection once: the next other selection ends the outline.
    shown: bool,
}

impl ImportHighlight {
    /// Outline `node` (its selection is queued with the import and comes a frame later).
    pub fn on(node: NodeId) -> Self {
        Self {
            node: Some(node),
            shown: false,
        }
    }

    /// The outlined Import node.
    pub fn node(&self) -> Option<NodeId> {
        self.node
    }

    /// Follow this frame's selection: the outline waits until the Import node is the selection,
    /// then ends when the selection changes.
    pub fn follow(&mut self, selection: &[NodeId]) {
        let Some(h) = self.node else {
            return;
        };
        if selection == [h] {
            self.shown = true;
        } else if self.shown {
            *self = Self::default();
        }
    }
}

/// What a file was when its facts were read: modification time and length (`None`: missing).
type FileStamp = Option<(std::time::SystemTime, u64)>;

type FactsTicket = IoTicket<(FileStamp, Result<FileFacts, String>)>;

/// Seconds between two checks of a known file's stamp.
pub const FACTS_RECHECK_S: f64 = 2.0;

/// The stamp of `path` now.
fn file_stamp(path: &Path) -> FileStamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Facts of one file, with the stamp they were read at and the last check of it.
struct KnownFacts {
    result: Result<FileFacts, String>,
    stamp: FileStamp,
    checked_at: f64,
}

/// Shared through `Extensions`: the facts of imported files by path, read on an IO thread
/// (never on the UI thread). The import controller puts the facts it read; the inspector asks
/// for the facts of an Import node's file with [`FactsCache::get_or_request`]. Every
/// [`FACTS_RECHECK_S`] seconds a known file's modification time and length are checked, and the
/// facts are read again when they changed: a file that was missing and is back, or a file that
/// another program wrote again, does not keep old facts (an error included) for the session.
#[derive(Default)]
pub struct FactsCache {
    known: HashMap<PathBuf, KnownFacts>,
    pending: Vec<(PathBuf, FactsTicket)>,
}

impl FactsCache {
    /// Remember facts read elsewhere (just now, from the file as it is).
    pub fn put(&mut self, path: &Path, facts: FileFacts) {
        let known = KnownFacts {
            result: Ok(facts),
            stamp: file_stamp(path),
            checked_at: f64::NEG_INFINITY,
        };
        self.known.insert(path.to_path_buf(), known);
    }

    /// The facts of `path`: `None` while they are read (a read is started the first time, and
    /// again when the file changed).
    pub fn get_or_request(
        &mut self,
        app: &mut AppState,
        path: &Path,
    ) -> Option<&Result<FileFacts, String>> {
        self.poll();
        let now = app.clock();
        if let Some(k) = self.known.get_mut(path)
            && now - k.checked_at >= FACTS_RECHECK_S
        {
            k.checked_at = now;
            if file_stamp(path) != k.stamp {
                self.known.remove(path);
            }
        }
        if !self.known.contains_key(path)
            && !self.pending.iter().any(|(p, _)| p == path)
            && let Some(io) = app.io()
        {
            let owned = path.to_path_buf();
            let ticket = io.submit(move || (file_stamp(&owned), probe_file(&owned)));
            self.pending.push((path.to_path_buf(), ticket));
        }
        self.known.get(path).map(|k| &k.result)
    }

    /// A read is running.
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Take finished reads.
    pub fn poll(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        for (path, ticket) in pending {
            let (result, stamp) = match ticket.try_take() {
                None => {
                    self.pending.push((path, ticket));
                    continue;
                }
                Some(Ok((stamp, r))) => (r, stamp),
                Some(Err(e)) => (Err(e.to_string()), file_stamp(&path)),
            };
            let known = KnownFacts {
                result,
                stamp,
                checked_at: f64::NEG_INFINITY,
            };
            self.known.insert(path, known);
        }
    }
}

impl std::fmt::Debug for FactsCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FactsCache")
            .field("known", &self.known.len())
            .field("pending", &self.pending.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::document::Document;

    fn facts(size: [u32; 2], bits: u8) -> FileFacts {
        FileFacts {
            kind: FileKind::Image,
            size_px: size,
            bits: Some(bits),
            float_range_m: None,
            sidecar: None,
        }
    }

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    #[test]
    fn defaults_follow_the_table_of_the_design() {
        // 2048 px at 8 m: 16 km, High 10 % = 1638 m, rounded to 1650 m
        let d = defaults(&facts([2048, 2048], 16));
        assert_eq!(d.pixel_m, 8.0);
        assert_eq!(d.world_size_m, [16384.0, 16384.0]);
        assert_eq!(
            (d.low_m, d.high_m, d.values_are_metres),
            (0.0, 1650.0, false)
        );
        // the sample: 512 px = 4096 m, High 409.6 rounds to 400
        assert_eq!(defaults(&facts([512, 512], 16)).high_m, 400.0);
        // tiny images reach the smallest world, High is at least 200 m
        let small = defaults(&facts([16, 8], 8));
        assert_eq!(small.world_size_m, [2048.0, 1024.0], "aspect kept");
        assert_eq!(small.high_m, 200.0);
        // huge images are clamped, High at most 4000 m
        let big = defaults(&facts([20000, 10000], 16));
        assert_eq!(big.world_size_m, [65536.0, 32768.0]);
        assert_eq!(big.high_m, 4000.0);
        // a mesh gets the template's world
        let mesh = FileFacts {
            kind: FileKind::Mesh,
            size_px: [0, 0],
            bits: None,
            float_range_m: None,
            sidecar: None,
        };
        assert_eq!(defaults(&mesh).world_size_m, [8192.0, 8192.0]);
        assert_eq!(defaults(&mesh).high_m, 800.0);
    }

    #[test]
    fn float_and_sidecar_files_keep_their_metres() {
        let mut f = facts([100, 100], 32);
        f.float_range_m = Some([-12.5, 830.0]);
        let d = defaults(&f);
        assert_eq!(
            (d.low_m, d.high_m, d.values_are_metres),
            (-12.5, 830.0, true)
        );
        f.float_range_m = Some([5.0, 5.0]);
        assert_eq!(defaults(&f).high_m, 6.0, "a flat file still has a span");
        let mut r = facts([100, 50], 16);
        r.sidecar = Some(SidecarWorld {
            px_m: Some(20.0),
            height_range_m: [100.0, 900.0],
        });
        let d = defaults(&r);
        assert_eq!(d.pixel_m, 20.0);
        assert_eq!(
            d.world_size_m,
            [2048.0, 1024.0],
            "short edge raised, aspect kept"
        );
        assert_eq!(
            (d.low_m, d.high_m, d.values_are_metres),
            (100.0, 900.0, false)
        );
    }

    #[test]
    fn the_starter_has_four_nodes_three_wires_and_the_template_frames() {
        let reg = registry();
        let path = Path::new("/maps/alps-16bit.png");
        let (p, ids) = starter(path, &facts([2048, 1024], 16), &reg);
        assert_eq!(p.name, "alps-16bit");
        assert_eq!(p.graph.nodes.len(), 4);
        assert_eq!(p.graph.edges.len(), 3);
        assert_eq!(p.world.rect.size().x, 16384.0);
        assert_eq!(p.world.rect.size().y, 8192.0);
        assert_eq!(p.world.height_range, (0.0, 1650.0));
        let import = &p.graph.nodes[&ids.import];
        assert_eq!(
            import.params.get("file"),
            Some(&ParamValue::FilePath("/maps/alps-16bit.png".into()))
        );
        assert_eq!(import.params.get("high"), Some(&ParamValue::Float(1650.0)));
        let pm = &p.graph.nodes[&ids.palette_map.unwrap()];
        assert_eq!(
            pm.params.get("mode"),
            Some(&ParamValue::Enum("natural".into()))
        );
        let colour = &p.graph.nodes[&ids.colour_out.unwrap()];
        assert!(writes(colour, "color"));
        assert_eq!(
            colour.params.get("depth"),
            Some(&ParamValue::Enum("u8".into()))
        );
        assert_eq!(world_follows(&p), Some(ids.import));
        let frames: Vec<FrameDoc> =
            serde_json::from_value(p.settings[FRAMES_SETTING].clone()).unwrap();
        let titles: Vec<&str> = frames.iter().map(|f| f.title.as_str()).collect();
        assert_eq!(titles, ["Import", "Colour", "Outputs"]);
        assert!(p.graph.check(&reg).is_empty(), "{:?}", p.graph.check(&reg));
    }

    #[test]
    fn without_the_colour_pack_the_starter_has_no_colour_branch() {
        let mut reg = Registry::new();
        terrane_pack_trial::register(&mut reg);
        let (p, ids) = starter(Path::new("h.png"), &facts([64, 64], 8), &reg);
        assert_eq!(p.graph.nodes.len(), 2);
        assert!(ids.palette_map.is_none() && ids.colour_out.is_none());
    }

    #[test]
    fn adding_reuses_a_free_height_output_else_makes_one() {
        let reg = registry();
        let (p, ids) = starter(Path::new("/a.png"), &facts([64, 64], 16), &reg);
        // the starter's height Output is taken: a new one is made
        let plan = add_plan(&p.graph, &p.world, Path::new("/b.png"), &facts([32, 32], 8));
        assert_eq!(plan.tx.label, "Import b.png");
        assert_ne!(plan.output, ids.height_out);
        let mut doc = Document::from_project(p.clone(), None);
        let before = doc.project.graph.clone();
        let inverse = plan.tx.apply(&mut doc).unwrap();
        assert_eq!(doc.project.graph.nodes.len(), 6);
        let import = &doc.project.graph.nodes[&plan.import];
        // the import takes the document's height range
        assert_eq!(
            import.params.get("high"),
            Some(&ParamValue::Float(f64::from(
                doc.project.world.height_range.1
            )))
        );
        crate::edits::apply_all(&inverse, &mut doc).unwrap();
        assert_eq!(
            doc.project.graph.nodes, before.nodes,
            "undo restores the graph"
        );
        assert_eq!(doc.project.graph.edges, before.edges);
        // a free height Output is reused
        let mut g = GraphDoc::new();
        let out = g.add_node(output_node("height", "height", [0.0, 0.0]));
        let plan = add_plan(
            &g,
            &WorldInfo::default(),
            Path::new("/c.png"),
            &facts([8, 8], 8),
        );
        assert_eq!(plan.output, out);
    }

    #[test]
    fn adding_a_file_with_a_world_sidecar_keeps_its_metres() {
        let mut f = facts([16, 16], 16);
        f.sidecar = Some(SidecarWorld {
            px_m: Some(5.0),
            height_range_m: [-40.0, 1200.0],
        });
        let plan = add_plan(
            &GraphDoc::new(),
            &WorldInfo::default(),
            Path::new("/h.r16"),
            &f,
        );
        let mut doc = Document::from_project(Project::new("T"), None);
        plan.tx.apply(&mut doc).unwrap();
        let n = &doc.project.graph.nodes[&plan.import];
        assert_eq!(n.params.get("low"), Some(&ParamValue::Float(-40.0)));
        assert_eq!(n.params.get("high"), Some(&ParamValue::Float(1200.0)));
    }

    #[test]
    fn the_facts_cache_reads_a_file_again_when_it_changed() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("m.obj");
        let mut app = AppState::default();
        let mut cache = FactsCache::default();
        let wait = |app: &mut AppState, cache: &mut FactsCache, t: f64| {
            app.frame_at(t);
            let t0 = std::time::Instant::now();
            loop {
                if let Some(r) = cache.get_or_request(app, &path) {
                    return r.clone();
                }
                assert!(t0.elapsed().as_secs() < 20, "the read finishes");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        assert!(wait(&mut app, &mut cache, 0.0).is_err(), "missing");
        std::fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        assert!(
            wait(&mut app, &mut cache, 0.5).is_err(),
            "not checked again yet"
        );
        let back = wait(&mut app, &mut cache, 0.5 + FACTS_RECHECK_S);
        assert_eq!(back.map(|f| f.kind), Ok(FileKind::Mesh), "the file is back");
    }

    #[test]
    fn heights_follow_the_world_only_in_a_starter_document() {
        let reg = registry();
        let (p, ids) = starter(Path::new("/a.png"), &facts([64, 64], 16), &reg);
        let tx = set_heights(&p, ids.import, 10.0, 900.0);
        assert_eq!(tx.edits.len(), 3, "Low, High and the world in one step");
        let mut other = p.clone();
        other.settings.remove(WORLD_FOLLOWS_SETTING);
        assert_eq!(set_heights(&other, ids.import, 10.0, 900.0).edits.len(), 2);
        let w = set_pixel_size(&p.world, [100, 50], 4.0).unwrap();
        assert_eq!((w.rect.size().x, w.rect.size().y), (400.0, 200.0));
        assert!(set_pixel_size(&p.world, [100, 50], 0.0).is_none());
        assert_eq!(pixel_size_of(&w, [100, 50]), Some(4.0));
        assert_eq!(ImportInto::parse("ask"), Some(ImportInto::Ask));
        assert_eq!(ImportInto::parse("nope"), None);
        assert_eq!(ImportInto::New.id(), "new");
    }
    #[test]
    fn the_outline_waits_for_the_import_selection_then_ends_with_the_next_one() {
        let n = NodeId(4);
        let mut h = ImportHighlight::on(n);
        h.follow(&[NodeId(1)]);
        assert_eq!(h.node(), Some(n), "the queued selection is not there yet");
        h.follow(&[n]);
        h.follow(&[n]);
        assert_eq!(h.node(), Some(n));
        h.follow(&[]);
        assert_eq!(h.node(), None);
    }
}
