//! The `.terrane` project file (plan 2.8: `name.terrane` JSON plus `name.assets/`).
//!
//! Owner: E6.
//!
//! Layout of version 1 (pretty-printed JSON, keys sorted):
//!
//! ```text
//! {
//!   "format": "terrane.project", "version": 1, "generator": "terrane-core 0.1.0",
//!   "name": "Valley",
//!   "world": { WorldInfo },
//!   "graph": { "next_id": 7,
//!              "nodes": [ {"id": 1, "type": "pack.node", "params": {id: ParamValue}, "bypass": false,
//!                          "override_res": null, "label": null, "pos": [x, y],
//!                          "note": "text"} ],    // `note` only when the node has one (HL13)
//!              "edges": [ {"from": {"node": 1, "port": "height"}, "to": {...}, "slot": 0} ] },
//!   "resources": [ ResourceMeta ],       // files in name.assets/
//!   "settings": { ... }                  // app settings of the document (build profiles, view)
//! }
//! ```
//!
//! **Nothing is lost on load and save** (plan 2.8): nodes of unknown types are kept as they are
//! (they load as ordinary [`NodeDoc`]s whose type the registry does not know: placeholders, see
//! [`Project::placeholders`]); parameter values that this version cannot read, unknown keys of
//! a node, of the graph and of the top level, and edges that cannot be read are kept in
//! [`Preserved`] and written back unchanged. Floats are written by serde_json with
//! `float_roundtrip`, so values read back bit for bit.
//!
//! Older files are migrated first (`project::migrate`). Project, autosave and resource writes
//! run on the IO threads ([`Project::save_on`], [`Project::autosave_on`]): the caller turns the
//! document into bytes (fast, on its own thread) and an IO thread writes the asset files, then
//! the project file (atomic rename), then removes asset files nothing refers to any more.

use super::migrate::{self, MigrateError, MigrationReport};
use super::resources::{
    AssetSaveReport, ResourceError, ResourceMeta, ResourceProblem, ResourceStore, read_capped,
    write_atomic,
};
use crate::eval::request::ResourceTable;
use crate::eval::threads::{IoThreads, IoTicket};
use crate::graph::{Edge, GraphDoc, NodeDoc, NodeId};
use crate::params::{ParamValue, Params};
use crate::registry::Registry;
use crate::world::WorldInfo;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

pub use super::migrate::{CURRENT_VERSION as VERSION, FORMAT_ID};

/// File extension of a project.
pub const PROJECT_EXT: &str = "terrane";
/// Suffix of the assets folder next to a project (`name.assets`).
pub const ASSETS_EXT: &str = "assets";
/// Largest project file read (the JSON only; assets are separate).
pub const MAX_PROJECT_BYTES: u64 = 512 << 20;
/// Autosave period (plan 2.8).
pub const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(60);
/// The `generator` value written into saved files.
pub const GENERATOR: &str = concat!("terrane-core ", env!("CARGO_PKG_VERSION"));

/// Errors of loading and saving a project.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ProjectError {
    #[error("{path}: {msg}")]
    Io { path: String, msg: String },
    #[error("project JSON: {0}")]
    Json(String),
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    #[error("project file is damaged: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("io thread: {0}")]
    Thread(String),
}

/// Parts of a file this version does not understand, kept so a save writes them back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preserved {
    /// Unknown top-level keys.
    pub top: Map<String, Value>,
    /// Unknown keys of the `graph` object.
    pub graph: Map<String, Value>,
    /// Per node: unknown keys and unreadable parameter values.
    pub nodes: BTreeMap<NodeId, PreservedNode>,
    /// Edges that could not be read.
    pub edges: Vec<Value>,
    /// Unknown keys of edges that were read, by edge (written back while the edge exists).
    pub edge_extra: BTreeMap<Edge, Map<String, Value>>,
}

/// Unknown parts of one node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreservedNode {
    /// Unknown keys of the node object.
    pub extra: Map<String, Value>,
    /// Parameter values that could not be read (for example of a kind added by a later version).
    pub params: Map<String, Value>,
}

impl PreservedNode {
    pub fn is_empty(&self) -> bool {
        self.extra.is_empty() && self.params.is_empty()
    }
}

/// A node whose type the registry does not know. It stays in the graph with its params; the
/// graph shows it with the ports its edges use, and evaluating through it is an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    pub node: NodeId,
    pub type_id: String,
    /// Input ports named by incoming edges, sorted.
    pub inputs: Vec<String>,
    /// Output ports named by outgoing edges, sorted.
    pub outputs: Vec<String>,
}

/// What loading found.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadReport {
    pub migration: MigrationReport,
    /// Parts kept without being understood, and other notes for the user.
    pub warnings: Vec<String>,
    /// Resources whose file is missing or damaged (kept as missing entries).
    pub resource_problems: Vec<ResourceProblem>,
}

/// A loaded project and its report.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub project: Project,
    pub report: LoadReport,
}

/// What a save did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveReport {
    pub path: PathBuf,
    /// Bytes of the project file.
    pub bytes: u64,
    pub assets: AssetSaveReport,
    /// Resources listed but not written (missing at load; their files are not in a new folder).
    pub missing_resources: usize,
    /// Name of the thread that wrote.
    pub thread: Option<String>,
}

/// A project document: world, graph, resources, document settings and the preserved parts.
#[derive(Clone, Debug)]
pub struct Project {
    pub name: String,
    pub world: WorldInfo,
    pub graph: GraphDoc,
    pub resources: ResourceStore,
    /// Document settings owned by the app (build profiles, view); written as they are.
    pub settings: Map<String, Value>,
    pub preserved: Preserved,
}

impl Default for Project {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

/// `name.terrane` -> `name.assets` in the same folder; other names get `.assets` appended.
pub fn assets_dir(project_path: &Path) -> PathBuf {
    let is_project = project_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(PROJECT_EXT));
    if is_project {
        project_path.with_extension(ASSETS_EXT)
    } else {
        let mut s = project_path.as_os_str().to_os_string();
        s.push(".");
        s.push(ASSETS_EXT);
        PathBuf::from(s)
    }
}

/// The autosave folder: `$XDG_STATE_HOME/terrane/autosave`, else
/// `$HOME/.local/state/terrane/autosave`; `None` if neither variable is set (plan 2.8).
pub fn autosave_dir() -> Option<PathBuf> {
    autosave_dir_from(
        std::env::var_os("XDG_STATE_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// [`autosave_dir`] from given values (an empty or relative `XDG_STATE_HOME` is ignored, as the
/// XDG rules say).
pub fn autosave_dir_from(state_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let base = match state_home {
        Some(p) if p.is_absolute() => p,
        _ => home.filter(|h| h.is_absolute())?.join(".local/state"),
    };
    Some(base.join("terrane").join("autosave"))
}

/// The autosave file of a project name in `dir`: the name with characters other than letters,
/// digits, `-` and `_` replaced by `_`, then `.terrane`.
pub fn autosave_path(dir: &Path, name: &str) -> PathBuf {
    let mut clean: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    if clean.is_empty() {
        clean = "untitled".into();
    }
    dir.join(format!("{clean}.{PROJECT_EXT}"))
}

/// The bytes of a save, made on the caller's thread; [`SaveJob::run`] writes them (on an IO
/// thread through [`Project::save_on`]).
#[derive(Clone, Debug)]
pub struct SaveJob {
    pub path: PathBuf,
    json: Vec<u8>,
    store: ResourceStore,
}

impl SaveJob {
    /// Writes the asset files, then the project file (atomic), then removes asset files nothing
    /// refers to.
    pub fn run(self) -> Result<SaveReport, ProjectError> {
        let dir = assets_dir(&self.path);
        let assets = self.store.write_assets(&dir)?;
        write_atomic(&self.path, &self.json).map_err(|e| ProjectError::Io {
            path: self.path.display().to_string(),
            msg: e.to_string(),
        })?;
        let removed = self.store.prune_assets(&dir)?;
        Ok(SaveReport {
            bytes: self.json.len() as u64,
            assets: AssetSaveReport { removed, ..assets },
            missing_resources: self.store.missing().count(),
            thread: std::thread::current().name().map(str::to_string),
            path: self.path,
        })
    }
}

fn corrupt(m: impl Into<String>) -> ProjectError {
    ProjectError::Corrupt(m.into())
}

fn opt_field<T: serde::de::DeserializeOwned>(
    o: &mut Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Option<T>, ProjectError> {
    match o.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v)
            .map(Some)
            .map_err(|e| corrupt(format!("{what}: `{key}`: {e}"))),
    }
}

impl Project {
    /// An empty project with the default world.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            world: WorldInfo::default(),
            graph: GraphDoc::new(),
            resources: ResourceStore::new(),
            settings: Map::new(),
            preserved: Preserved::default(),
        }
    }

    /// The resource table for evaluation requests (`EvalOpts::resources`).
    pub fn resource_table(&self) -> Arc<ResourceTable> {
        Arc::new(self.resources.table())
    }

    /// Nodes whose type `reg` does not know, with the ports their edges use.
    pub fn placeholders(&self, reg: &Registry) -> Vec<Placeholder> {
        let mut out = Vec::new();
        for (id, n) in &self.graph.nodes {
            if reg.spec(&n.type_id).is_some() {
                continue;
            }
            let mut inputs = BTreeSet::new();
            let mut outputs = BTreeSet::new();
            for e in &self.graph.edges {
                if e.to.node == *id {
                    inputs.insert(e.to.port.clone());
                }
                if e.from.node == *id {
                    outputs.insert(e.from.port.clone());
                }
            }
            out.push(Placeholder {
                node: *id,
                type_id: n.type_id.clone(),
                inputs: inputs.into_iter().collect(),
                outputs: outputs.into_iter().collect(),
            });
        }
        out
    }

    /// Makes relative file parameters that name a file in `dir` (the project's folder)
    /// absolute. The engine reads a relative path from the working folder, so a project that
    /// keeps its files next to it (a shipped template, a hand-written or `terrane spec make`
    /// project) only evaluates when started from its own folder; callers that load a project
    /// from a path call this with the path's folder. A relative path that names no file in
    /// `dir` is kept as it is (it may still be meant relative to the working folder).
    pub fn resolve_files_next_to(&mut self, dir: &Path) {
        for node in self.graph.nodes.values_mut() {
            let found: Vec<(String, String)> = node
                .params
                .iter()
                .filter_map(|(id, v)| match v {
                    ParamValue::FilePath(p) if !p.is_empty() && Path::new(p).is_relative() => {
                        let full = dir.join(p);
                        full.is_file()
                            .then(|| (id.to_string(), full.to_string_lossy().into_owned()))
                    }
                    _ => None,
                })
                .collect();
            for (id, full) in found {
                node.params.set(id, ParamValue::FilePath(full));
            }
        }
    }

    // ---- reading -------------------------------------------------------------------------

    /// Reads a project from JSON text; resources are listed but not loaded (all missing).
    pub fn from_json_str(s: &str) -> Result<Loaded, ProjectError> {
        let v: Value = serde_json::from_str(s).map_err(|e| ProjectError::Json(e.to_string()))?;
        Self::from_value(v, None)
    }

    /// Reads a project from a JSON value, migrating it first. With `assets`, resources are
    /// loaded from that folder; problems with single resources are reported, not fatal.
    pub fn from_value(v: Value, assets: Option<&Path>) -> Result<Loaded, ProjectError> {
        let (v, migration) = migrate::migrate(v)?;
        let Value::Object(mut top) = v else {
            return Err(MigrateError::NotAnObject.into());
        };
        let mut warnings = Vec::new();
        top.remove("format");
        top.remove("version");
        top.remove("generator");
        let name: String =
            opt_field(&mut top, "name", "project")?.unwrap_or_else(|| "Untitled".into());
        let world: WorldInfo = match opt_field(&mut top, "world", "project")? {
            Some(w) => w,
            None => {
                warnings.push("the file has no world; the default world is used".into());
                WorldInfo::default()
            }
        };
        world.validate().map_err(ProjectError::Corrupt)?;
        let settings: Map<String, Value> =
            opt_field(&mut top, "settings", "project")?.unwrap_or_default();
        let metas: Vec<ResourceMeta> =
            opt_field(&mut top, "resources", "project")?.unwrap_or_default();
        let mut seen = BTreeSet::new();
        for m in &metas {
            if !seen.insert(m.id) {
                return Err(corrupt(format!("resource {} is listed twice", m.id.0)));
            }
        }
        let mut preserved = Preserved::default();
        let graph = match top.remove("graph") {
            None | Some(Value::Null) => GraphDoc::new(),
            Some(Value::Object(g)) => Self::decode_graph(g, &mut preserved, &mut warnings)?,
            Some(_) => return Err(corrupt("`graph` is not an object")),
        };
        for k in top.keys() {
            warnings.push(format!("unknown key `{k}` kept"));
        }
        preserved.top = top;
        let (resources, resource_problems) = match assets {
            Some(dir) => ResourceStore::load_assets(dir, &metas),
            None => (ResourceStore::unloaded(&metas), Vec::new()),
        };
        Ok(Loaded {
            project: Project {
                name,
                world,
                graph,
                resources,
                settings,
                preserved,
            },
            report: LoadReport {
                migration,
                warnings,
                resource_problems,
            },
        })
    }

    fn decode_graph(
        mut g: Map<String, Value>,
        preserved: &mut Preserved,
        warnings: &mut Vec<String>,
    ) -> Result<GraphDoc, ProjectError> {
        let mut doc = GraphDoc::new();
        let next_id: u64 = opt_field(&mut g, "next_id", "graph")?.unwrap_or(0);
        let nodes: Vec<Value> = opt_field(&mut g, "nodes", "graph")?.unwrap_or_default();
        let edges: Vec<Value> = opt_field(&mut g, "edges", "graph")?.unwrap_or_default();
        for n in nodes {
            let (id, node, keep) = Self::decode_node(n, warnings)?;
            if doc.nodes.contains_key(&id) {
                return Err(corrupt(format!("node {} is listed twice", id.0)));
            }
            doc.nodes.insert(id, node);
            if !keep.is_empty() {
                preserved.nodes.insert(id, keep);
            }
        }
        for e in edges {
            match serde_json::from_value::<Edge>(e.clone()) {
                Ok(edge) => {
                    if let Value::Object(mut o) = e {
                        for k in ["from", "to", "slot"] {
                            o.remove(k);
                        }
                        if !o.is_empty() {
                            warnings.push(format!(
                                "edge {}:{} -> {}:{}: unknown keys kept",
                                edge.from.node.0, edge.from.port, edge.to.node.0, edge.to.port
                            ));
                            preserved.edge_extra.insert(edge.clone(), o);
                        }
                    }
                    if !doc.nodes.contains_key(&edge.from.node)
                        || !doc.nodes.contains_key(&edge.to.node)
                    {
                        warnings.push(format!(
                            "edge {}:{} -> {}:{} names a node that does not exist",
                            edge.from.node.0, edge.from.port, edge.to.node.0, edge.to.port
                        ));
                    }
                    doc.edges.push(edge);
                }
                Err(err) => {
                    warnings.push(format!("an edge could not be read ({err}); kept as it is"));
                    preserved.edges.push(e);
                }
            }
        }
        let max_id = doc
            .nodes
            .keys()
            .next_back()
            .map_or(0, |id| id.0.saturating_add(1));
        doc.next_id = next_id.max(max_id);
        for k in g.keys() {
            warnings.push(format!("unknown graph key `{k}` kept"));
        }
        preserved.graph = g;
        Ok(doc)
    }

    fn decode_node(
        v: Value,
        warnings: &mut Vec<String>,
    ) -> Result<(NodeId, NodeDoc, PreservedNode), ProjectError> {
        let Value::Object(mut o) = v else {
            return Err(corrupt("a node is not an object"));
        };
        let id: u64 =
            opt_field(&mut o, "id", "node")?.ok_or_else(|| corrupt("a node has no `id`"))?;
        let type_id: String = opt_field(&mut o, "type", "node")?
            .ok_or_else(|| corrupt(format!("node {id} has no `type`")))?;
        let mut keep = PreservedNode::default();
        let mut params = Params::new();
        match o.remove("params") {
            None | Some(Value::Null) => {}
            Some(Value::Object(m)) => {
                for (k, pv) in m {
                    match serde_json::from_value::<ParamValue>(pv.clone()) {
                        Ok(val) => params.set(k, val),
                        Err(_) => {
                            warnings.push(format!(
                                "node {id}: value of parameter `{k}` could not be read; kept as it is"
                            ));
                            keep.params.insert(k, pv);
                        }
                    }
                }
            }
            Some(_) => return Err(corrupt(format!("node {id}: `params` is not an object"))),
        }
        let what = format!("node {id}");
        let mut node = NodeDoc::new(&type_id);
        node.params = params;
        node.bypass = opt_field(&mut o, "bypass", &what)?.unwrap_or(false);
        node.override_res = opt_field(&mut o, "override_res", &what)?;
        node.label = opt_field(&mut o, "label", &what)?;
        node.pos = opt_field(&mut o, "pos", &what)?.unwrap_or([0.0; 2]);
        node.note = opt_field(&mut o, "note", &what)?;
        if !o.is_empty() {
            warnings.push(format!(
                "node {id}: unknown keys kept: {}",
                o.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        keep.extra = o;
        Ok((NodeId(id), node, keep))
    }

    /// Reads `path` and its assets folder.
    pub fn load(path: &Path) -> Result<Loaded, ProjectError> {
        let bytes = read_capped(path, MAX_PROJECT_BYTES).map_err(|e| ProjectError::Io {
            path: path.display().to_string(),
            msg: e.to_string(),
        })?;
        let v: Value =
            serde_json::from_slice(&bytes).map_err(|e| ProjectError::Json(e.to_string()))?;
        Self::from_value(v, Some(&assets_dir(path)))
    }

    /// [`Project::load`] on an IO thread.
    pub fn load_on(io: &IoThreads, path: PathBuf) -> IoTicket<Result<Loaded, ProjectError>> {
        io.submit(move || Self::load(&path))
    }

    // ---- writing -------------------------------------------------------------------------

    /// Through JSON text rather than `serde_json::to_value`: an f32 then keeps its shortest
    /// form (`0.1`, not the widened `0.10000000149011612`); both read back to the same bits.
    fn encode<T: serde::Serialize>(v: &T) -> Result<Value, ProjectError> {
        let text = serde_json::to_string(v).map_err(|e| ProjectError::Json(e.to_string()))?;
        serde_json::from_str(&text).map_err(|e| ProjectError::Json(e.to_string()))
    }

    /// The project as a JSON value (current version, preserved parts merged back).
    pub fn to_value(&self) -> Result<Value, ProjectError> {
        let mut nodes = Vec::with_capacity(self.graph.nodes.len());
        for (id, n) in &self.graph.nodes {
            let keep = self.preserved.nodes.get(id);
            let mut o = keep.map(|k| k.extra.clone()).unwrap_or_default();
            let mut params = keep.map(|k| k.params.clone()).unwrap_or_default();
            for (k, v) in n.params.iter() {
                params.insert(k.to_string(), Self::encode(v)?);
            }
            o.insert("id".into(), Value::from(id.0));
            o.insert("type".into(), Value::from(n.type_id.clone()));
            o.insert("params".into(), Value::Object(params));
            o.insert("bypass".into(), Value::from(n.bypass));
            o.insert("override_res".into(), Self::encode(&n.override_res)?);
            o.insert("label".into(), Self::encode(&n.label)?);
            o.insert("pos".into(), Self::encode(&n.pos)?);
            // HL13: a node without a note has no `note` key, so older files save unchanged
            if let Some(note) = &n.note {
                o.insert("note".into(), Value::from(note.clone()));
            }
            nodes.push(Value::Object(o));
        }
        let mut edges = Vec::with_capacity(self.graph.edges.len() + self.preserved.edges.len());
        for e in &self.graph.edges {
            let mut v = Self::encode(e)?;
            if let (Some(extra), Value::Object(o)) = (self.preserved.edge_extra.get(e), &mut v) {
                for (k, x) in extra {
                    o.entry(k.clone()).or_insert_with(|| x.clone());
                }
            }
            edges.push(v);
        }
        edges.extend(self.preserved.edges.iter().cloned());
        let mut g = self.preserved.graph.clone();
        g.insert("next_id".into(), Value::from(self.graph.next_id));
        g.insert("nodes".into(), Value::Array(nodes));
        g.insert("edges".into(), Value::Array(edges));

        let mut top = self.preserved.top.clone();
        top.insert("format".into(), Value::from(FORMAT_ID));
        top.insert("version".into(), Value::from(VERSION));
        top.insert("generator".into(), Value::from(GENERATOR));
        top.insert("name".into(), Value::from(self.name.clone()));
        top.insert("world".into(), Self::encode(&self.world)?);
        top.insert("graph".into(), Value::Object(g));
        top.insert(
            "resources".into(),
            Self::encode(&self.resources.all_metas())?,
        );
        top.insert("settings".into(), Value::Object(self.settings.clone()));
        Ok(Value::Object(top))
    }

    /// The project file text (pretty JSON, newline at the end).
    pub fn to_json_string(&self) -> Result<String, ProjectError> {
        let mut s = serde_json::to_string_pretty(&self.to_value()?)
            .map_err(|e| ProjectError::Json(e.to_string()))?;
        s.push('\n');
        Ok(s)
    }

    /// Prepares a save to `path` on the calling thread (JSON text and a shared copy of the
    /// store). The document can change as soon as this returns.
    pub fn save_job(&self, path: PathBuf) -> Result<SaveJob, ProjectError> {
        Ok(SaveJob {
            path,
            json: self.to_json_string()?.into_bytes(),
            store: self.resources.clone(),
        })
    }

    /// Saves to `path` (and its assets folder) on the calling thread.
    pub fn save(&self, path: &Path) -> Result<SaveReport, ProjectError> {
        self.save_job(path.to_path_buf())?.run()
    }

    /// Saves on an IO thread. An error while preparing is returned through the ticket too.
    pub fn save_on(
        &self,
        io: &IoThreads,
        path: PathBuf,
    ) -> IoTicket<Result<SaveReport, ProjectError>> {
        let job = self.save_job(path);
        io.submit(move || job?.run())
    }

    /// Autosave into `dir` (normally [`autosave_dir`]) on an IO thread, as
    /// [`autosave_path`]`(dir, name)`.
    pub fn autosave_on(
        &self,
        io: &IoThreads,
        dir: &Path,
    ) -> IoTicket<Result<SaveReport, ProjectError>> {
        let path = autosave_path(dir, &self.name);
        let job = self.save_job(path);
        let dir = dir.to_path_buf();
        io.submit(move || {
            std::fs::create_dir_all(&dir).map_err(|e| ProjectError::Io {
                path: dir.display().to_string(),
                msg: e.to_string(),
            })?;
            job?.run()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Resource, ResourceId};
    use crate::graph::PortRef;
    use crate::paint::{PaintLayer, PaintOp, Stroke};
    use crate::params::{GradientStop, GradientValue};
    use serde_json::json;

    #[test]
    fn relative_files_next_to_the_project_become_absolute() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("t.files")).unwrap();
        std::fs::write(d.path().join("t.files/h.png"), b"png").unwrap();
        let mut p = Project::new("t");
        let mut add = |v: &str| {
            let mut n = NodeDoc::new("import.import");
            n.params.set("file", ParamValue::FilePath(v.into()));
            p.graph.add_node(n)
        };
        let next_to = add("t.files/h.png");
        let missing = add("t.files/none.png");
        let empty = add("");
        let absolute = add("/no/such/file.png");
        p.resolve_files_next_to(d.path());
        let file = |id: NodeId| p.graph.nodes[&id].params.get("file").cloned();
        let want = d
            .path()
            .join("t.files/h.png")
            .to_string_lossy()
            .into_owned();
        assert_eq!(file(next_to), Some(ParamValue::FilePath(want)));
        assert_eq!(
            file(missing),
            Some(ParamValue::FilePath("t.files/none.png".into()))
        );
        assert_eq!(file(empty), Some(ParamValue::FilePath(String::new())));
        assert_eq!(
            file(absolute),
            Some(ParamValue::FilePath("/no/such/file.png".into()))
        );
    }

    /// A version-1 file with an unknown node type, an unknown param kind, unknown keys at every
    /// level, an unreadable edge and awkward floats.
    fn sample_file() -> Value {
        json!({
            "format": "terrane.project",
            "version": 1,
            "generator": "terrane-core 0.0.0",
            "name": "Valley",
            "world": WorldInfo::default(),
            "future_top": {"a": [1, 2, {"b": null}]},
            "graph": {
                "next_id": 9,
                "layout": "grid",
                "nodes": [
                    {"id": 1, "type": "trial.noise", "params": {
                        "scale": {"t": "Float", "v": 0.1},
                        "tiny": {"t": "Float", "v": 5e-324},
                        "seed": {"t": "Seed", "v": 18446744073709551615u64},
                        "tint": {"t": "Color", "v": [0.1, 0.2, 0.3, 1.0]}
                    }, "bypass": false, "override_res": null, "label": "Noise", "pos": [10.5, -3.25]},
                    {"id": 4, "type": "future.pack.glacier", "params": {
                        "flow": {"t": "Float", "v": 1.0e-7},
                        "spline": {"t": "Spline", "v": {"knots": [[0, 1], [2, 3]]}}
                    }, "bypass": true, "override_res": 2048, "label": null, "pos": [0.0, 0.0],
                     "color_tag": "teal", "frozen": {"since": 3}}
                ],
                "edges": [
                    {"from": {"node": 1, "port": "height"}, "to": {"node": 4, "port": "in"}, "slot": 0},
                    {"from": {"node": 4, "port": "out"}, "to": {"node": 1, "port": "x"}, "weight": 2, "slot": 0},
                    {"from": {"node": 4}, "to": "somewhere"}
                ]
            },
            "resources": [],
            "settings": {"build": {"profile": "Draft"}}
        })
    }

    #[test]
    fn round_trip_keeps_unknown_nodes_and_params() {
        let loaded = Project::from_value(sample_file(), None).unwrap();
        let p = &loaded.project;
        assert!(!loaded.report.migration.migrated());
        assert!(!loaded.report.warnings.is_empty());
        assert_eq!(p.name, "Valley");
        assert_eq!(p.graph.nodes.len(), 2);
        assert_eq!(p.graph.next_id, 9);
        let glacier = &p.graph.nodes[&NodeId(4)];
        assert_eq!(glacier.type_id, "future.pack.glacier");
        assert!(glacier.bypass);
        assert_eq!(glacier.override_res, Some(2048));
        assert_eq!(glacier.params.get("flow"), Some(&ParamValue::Float(1.0e-7)));
        let keep = &p.preserved.nodes[&NodeId(4)];
        assert!(keep.params.contains_key("spline"));
        assert_eq!(keep.extra["color_tag"], json!("teal"));
        assert_eq!(p.preserved.edges.len(), 1);
        assert_eq!(p.preserved.edge_extra.len(), 1);
        assert_eq!(p.graph.edges.len(), 2);
        assert!(p.preserved.graph.contains_key("layout"));
        assert!(p.preserved.top.contains_key("future_top"));
        // Bit-exact floats.
        let n1 = &p.graph.nodes[&NodeId(1)];
        assert_eq!(n1.params.get("tiny"), Some(&ParamValue::Float(5e-324)));
        assert_eq!(n1.params.get("seed"), Some(&ParamValue::Seed(u64::MAX)));
        assert_eq!(
            n1.params.get("tint"),
            Some(&ParamValue::Color([0.1, 0.2, 0.3, 1.0]))
        );

        // Save: everything of the input is in the output, unchanged (except `generator`).
        let out = p.to_value().unwrap();
        let mut want = sample_file();
        want["generator"] = json!(GENERATOR);
        assert_eq!(out, want);

        // Load-save twice gives the same text.
        let text1 = p.to_json_string().unwrap();
        let again = Project::from_json_str(&text1).unwrap().project;
        assert_eq!(again.to_json_string().unwrap(), text1);
    }

    #[test]
    fn a_node_note_round_trips_and_is_absent_without_one() {
        let mut p = Project::new("Notes");
        let a = p.graph.add_node(NodeDoc::new("trial.a"));
        let b = p.graph.add_node(NodeDoc::new("trial.b"));
        if let Some(n) = p.graph.nodes.get_mut(&a) {
            n.note = Some("Keep the ridge low".into());
        }
        let out = p.to_value().unwrap();
        let nodes = out["graph"]["nodes"].as_array().unwrap();
        assert_eq!(nodes[0]["note"], json!("Keep the ridge low"));
        assert!(nodes[1].get("note").is_none(), "no key without a note");
        let back = Project::from_value(out, None).unwrap();
        assert!(
            back.report.warnings.is_empty(),
            "{:?}",
            back.report.warnings
        );
        let g = &back.project.graph;
        assert_eq!(g.nodes[&a].note.as_deref(), Some("Keep the ridge low"));
        assert_eq!(g.nodes[&b].note, None);
    }

    /// `v` with every number as an f64: hand-written fixtures write `20` where a save writes
    /// `20.0`, which is the same value.
    fn numbers_as_f64(v: Value) -> Value {
        match v {
            Value::Number(n) => n.as_f64().map_or(Value::Number(n), Value::from),
            Value::Array(a) => Value::Array(a.into_iter().map(numbers_as_f64).collect()),
            Value::Object(o) => {
                Value::Object(o.into_iter().map(|(k, x)| (k, numbers_as_f64(x))).collect())
            }
            other => other,
        }
    }

    /// HL13: every committed fixture loads and saves to the same JSON (only `generator` may
    /// change), so the new note field changes no existing file.
    #[test]
    fn fixture_files_save_unchanged() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let mut stack = vec![dir];
        let mut checked = 0;
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(&d).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == PROJECT_EXT) {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let mut want: Value = serde_json::from_str(&text).unwrap();
                    let Ok(loaded) = Project::from_value(want.clone(), None) else {
                        continue; // a fixture of a broken file
                    };
                    if loaded.report.migration.migrated() {
                        continue;
                    }
                    let mut got = loaded.project.to_value().unwrap();
                    want["generator"] = Value::Null;
                    got["generator"] = Value::Null;
                    assert_eq!(
                        numbers_as_f64(got),
                        numbers_as_f64(want),
                        "{}",
                        path.display()
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked >= 10, "only {checked} fixtures checked");
    }

    #[test]
    fn placeholders_for_unknown_types() {
        let p = Project::from_value(sample_file(), None).unwrap().project;
        let reg = Registry::new();
        let ph = p.placeholders(&reg);
        assert_eq!(ph.len(), 2); // the empty registry knows neither type
        let g = ph.iter().find(|x| x.node == NodeId(4)).unwrap();
        assert_eq!(g.type_id, "future.pack.glacier");
        assert_eq!(g.inputs, vec!["in".to_string()]);
        assert_eq!(g.outputs, vec!["out".to_string()]);
        // The graph check names them as unknown types (they stay in the document).
        let issues = p.graph.check(&reg);
        assert!(issues.iter().any(|i| i.msg.contains("future.pack.glacier")));
    }

    #[test]
    fn migration_from_version_0() {
        let v0 = json!({
            "format": "terrane.project",
            "name": "old",
            "graph": {
                "nodes": {
                    "3": {"type_id": "trial.b", "params": {"k": {"t": "Int", "v": 4}}, "bypass": false,
                          "override_res": null, "label": null, "pos": [0.0, 0.0]},
                    "1": {"type_id": "trial.a", "params": {}, "bypass": false,
                          "override_res": null, "label": null, "pos": [0.0, 0.0]}
                },
                "edges": [{"from": {"node": 1, "port": "height"}, "to": {"node": 3, "port": "in"}, "slot": 0}],
                "next_id": 4
            }
        });
        let loaded = Project::from_value(v0, None).unwrap();
        assert_eq!(loaded.report.migration.from, 0);
        assert!(loaded.report.migration.migrated());
        let p = loaded.project;
        assert_eq!(p.name, "old");
        assert_eq!(p.graph.nodes[&NodeId(3)].type_id, "trial.b");
        assert_eq!(
            p.graph.nodes[&NodeId(3)].params.get("k"),
            Some(&ParamValue::Int(4))
        );
        assert_eq!(p.graph.edges.len(), 1);
        assert_eq!(p.graph.next_id, 4);
        assert!(p.graph.topo_order().is_ok());
        // The default world is used and the user is told.
        assert_eq!(p.world, WorldInfo::default());
        assert!(loaded.report.warnings.iter().any(|w| w.contains("world")));
        // Saved as the current version.
        let out = p.to_value().unwrap();
        assert_eq!(out["version"], json!(VERSION));
        assert!(out["graph"]["nodes"].is_array());
    }

    #[test]
    fn bad_files_are_errors_not_panics() {
        let cases = [
            json!([]),
            json!({"format": "x"}),
            json!({"format": FORMAT_ID, "version": 99}),
            json!({"format": FORMAT_ID, "version": 1, "graph": 5}),
            json!({"format": FORMAT_ID, "version": 1, "graph": {"nodes": [5]}}),
            json!({"format": FORMAT_ID, "version": 1, "graph": {"nodes": [{"type": "a"}]}}),
            json!({"format": FORMAT_ID, "version": 1, "graph": {"nodes": [{"id": 1}]}}),
            json!({"format": FORMAT_ID, "version": 1, "graph": {"nodes": [
                {"id": 1, "type": "a"}, {"id": 1, "type": "b"}]}}),
            json!({"format": FORMAT_ID, "version": 1, "graph": {"nodes": [
                {"id": 1, "type": "a", "params": 3}]}}),
            json!({"format": FORMAT_ID, "version": 1, "graph": {"nodes": [
                {"id": 1, "type": "a", "bypass": "yes"}]}}),
            json!({"format": FORMAT_ID, "version": 1, "world": 3}),
            json!({"format": FORMAT_ID, "version": 1, "resources": {}}),
            json!({"format": FORMAT_ID, "version": 1, "resources": [
                {"id": 1, "name": "a", "kind": "text", "revision": 1, "hash": "", "bytes": 0, "file": "a"},
                {"id": 1, "name": "a", "kind": "text", "revision": 1, "hash": "", "bytes": 0, "file": "a"}]}),
        ];
        for c in cases {
            assert!(Project::from_value(c.clone(), None).is_err(), "{c}");
        }
        assert!(matches!(
            Project::from_json_str("{not json"),
            Err(ProjectError::Json(_))
        ));
        assert!(matches!(
            Project::from_value(json!({"format": FORMAT_ID, "version": 99}), None),
            Err(ProjectError::Migrate(MigrateError::TooNew { .. }))
        ));
        // A degenerate world is refused with a clear message (it would make nodes overflow).
        for rect in [
            json!({"min": [0.0, 0.0], "max": [1e308, 1e308]}),
            json!({"min": [0.0, 0.0], "max": [1e-300, 1e-300]}),
            json!({"min": [100.0, 100.0], "max": [0.0, 0.0]}),
        ] {
            let mut w = serde_json::to_value(WorldInfo::default()).unwrap();
            w["rect"] = rect;
            let f = json!({"format": FORMAT_ID, "version": 1, "world": w});
            assert!(
                matches!(Project::from_value(f, None), Err(ProjectError::Corrupt(m)) if m.contains("world")),
            );
        }
        // Minimal valid file.
        let p = Project::from_value(json!({"format": FORMAT_ID, "version": 1}), None).unwrap();
        assert_eq!(p.project.name, "Untitled");
        assert!(p.project.graph.nodes.is_empty());
    }

    fn rich_project() -> Project {
        let mut p = Project::new("Ridge & Valley");
        p.world.seed = 42;
        let a = p.graph.add_node(NodeDoc::new("trial.a"));
        let mut b = NodeDoc::new("trial.b");
        b.params.set(
            "grad",
            ParamValue::Gradient(GradientValue {
                stops: vec![
                    GradientStop {
                        pos: 0.0,
                        color: [0.1, 0.2, 0.3, 1.0],
                    },
                    GradientStop {
                        pos: 1.0,
                        color: [1.0, 0.9, 0.8, 1.0],
                    },
                ],
            }),
        );
        let mut layer = PaintLayer::new();
        layer
            .push(Stroke::new(
                PaintOp::Paint,
                vec![[10.0, 10.0], [50.0, 20.0]],
                5.0,
            ))
            .unwrap();
        let rid = p
            .resources
            .insert("strokes", layer.to_resource().unwrap())
            .unwrap();
        b.params.set("paint", ParamValue::Paint(Some(rid)));
        let b = p.graph.add_node(b);
        p.graph
            .connect(Edge {
                from: PortRef::new(a, "height"),
                to: PortRef::new(b, "in"),
                slot: 0,
            })
            .unwrap();
        p.resources
            .insert("notes", Resource::Text("hello".into()))
            .unwrap();
        p.settings.insert("view".into(), json!({"sun": 135.0}));
        p
    }

    #[test]
    fn save_and_load_with_assets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("valley.terrane");
        let p = rich_project();
        let rep = p.save(&path).unwrap();
        assert_eq!(rep.assets.written.len(), 2);
        assert!(rep.bytes > 0);
        assert!(dir.path().join("valley.assets").is_dir());
        let loaded = Project::load(&path).unwrap();
        assert!(loaded.report.resource_problems.is_empty());
        let q = loaded.project;
        assert_eq!(q.name, p.name);
        assert_eq!(q.world, p.world);
        assert_eq!(q.graph, p.graph);
        assert_eq!(q.settings, p.settings);
        assert_eq!(q.resources.all_metas(), p.resources.all_metas());
        let rid = ResourceId(1);
        assert_eq!(
            q.resources.paint(rid).unwrap(),
            p.resources.paint(rid).unwrap()
        );
        assert_eq!(q.resource_table().revision(rid), Some(1));
        // An edit of the paint layer: new revision, new file, old file removed after the save.
        let mut q = q;
        let mut layer = q.resources.paint(rid).unwrap();
        layer
            .push(Stroke::dab(PaintOp::Erase, [12.0, 10.0], 2.0))
            .unwrap();
        let old = q.resources.meta(rid).unwrap().file.clone();
        q.resources.set(rid, layer.to_resource().unwrap()).unwrap();
        let rep = q.save(&path).unwrap();
        assert_eq!(rep.assets.written.len(), 1);
        assert_eq!(rep.assets.removed, vec![old]);
        let r = Project::load(&path).unwrap().project;
        assert_eq!(r.resources.revision(rid), Some(2));
        assert_eq!(r.resources.paint(rid).unwrap().len(), 2);
        // A missing asset is reported, the project still loads and keeps the entry.
        let f = r.resources.meta(ResourceId(2)).unwrap().file.clone();
        std::fs::remove_file(dir.path().join("valley.assets").join(&f)).unwrap();
        let l = Project::load(&path).unwrap();
        assert_eq!(l.report.resource_problems.len(), 1);
        assert_eq!(l.project.resources.all_metas(), r.resources.all_metas());
        assert!(matches!(
            Project::load(&dir.path().join("none.terrane")),
            Err(ProjectError::Io { .. })
        ));
    }

    #[test]
    fn saves_and_autosaves_run_on_io_threads() {
        let io = IoThreads::start().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut p = rich_project();
        let t = p.save_on(&io, dir.path().join("a.terrane"));
        // The document may change at once; the save has its own copy.
        p.name = "changed".into();
        let rep = t.wait().unwrap().unwrap();
        assert!(
            rep.thread
                .as_deref()
                .is_some_and(|n| n.starts_with("terrane-io-"))
        );
        let back = Project::load_on(&io, dir.path().join("a.terrane"))
            .wait()
            .unwrap()
            .unwrap();
        assert_eq!(back.project.name, "Ridge & Valley");
        let auto = dir.path().join("state/terrane/autosave");
        let rep = p.autosave_on(&io, &auto).wait().unwrap().unwrap();
        assert_eq!(rep.path, auto.join("changed.terrane"));
        assert!(rep.path.exists());
        assert!(auto.join("changed.assets").is_dir());
        io.wait_idle();
    }

    #[test]
    fn paths_and_autosave_location() {
        assert_eq!(
            assets_dir(Path::new("/a/b/valley.terrane")),
            PathBuf::from("/a/b/valley.assets")
        );
        assert_eq!(
            assets_dir(Path::new("/a/b/valley.json")),
            PathBuf::from("/a/b/valley.json.assets")
        );
        assert_eq!(
            autosave_dir_from(Some("/s".into()), Some("/h".into())),
            Some(PathBuf::from("/s/terrane/autosave"))
        );
        assert_eq!(
            autosave_dir_from(Some("rel".into()), Some("/h".into())),
            Some(PathBuf::from("/h/.local/state/terrane/autosave"))
        );
        assert_eq!(autosave_dir_from(None, None), None);
        assert_eq!(autosave_dir_from(None, Some("rel".into())), None);
        assert_eq!(
            autosave_path(Path::new("/x"), "Ridge & Valley/2"),
            PathBuf::from("/x/Ridge___Valley_2.terrane")
        );
        assert_eq!(
            autosave_path(Path::new("/x"), ""),
            PathBuf::from("/x/untitled.terrane")
        );
        let _ = autosave_dir();
        assert_eq!(AUTOSAVE_INTERVAL.as_secs(), 60);
        assert!(GENERATOR.starts_with("terrane-core "));
        assert_eq!(Project::default().name, "Untitled");
        assert!(PreservedNode::default().is_empty());
    }
}
