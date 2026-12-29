//! `terrane render`: runs the Render action of a Camera View node (plan 3.20, plan 5 "CLI").
//!
//! ```text
//! terrane render <project> [--node <camera view>] [--out DIR] [--res N]
//!                [--width W] [--height H] [--samples 1|4|16] [--passes beauty|all]
//!                [--threads N|auto] [--compute auto|cpu|gpu] ...
//! ```
//!
//! The node's inputs (height, colour, water depth, points) are evaluated on the whole world at
//! `--res` pixels across (default [`DEFAULT_RES`]); the action bakes the light, ray-marches the
//! picture and writes `render_<pass>.png` / `.exr` into `--out` (default `render`). Without
//! `--node` the project must hold exactly one Camera View. `--width`, `--height`, `--samples`
//! and `--passes` override the node's settings for this run only. The JSON summary on stdout
//! lists the files written and the time of each stage.
//!
//! Owner: N20.

use crate::cmd::eval::{MAX_RES, MIN_RES, evaluate, find_node, load_project};
use crate::{CliError, EvalFlags, Setup, emit, registry};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use terrane_core::ctx::{MemBackend, Quality, ViewInfo};
use terrane_core::error::NodeError;
use terrane_core::graph::{GraphSnapshot, NodeId};
use terrane_core::node::ActionResult;
use terrane_core::params::{ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Type id of the node `terrane render` runs.
pub const CAMERA_VIEW: &str = "render.camera_view";
/// Id of its action.
pub const RENDER_ACTION: &str = "render";
/// Default terrain resolution of a render (pixels across the world).
pub const DEFAULT_RES: u32 = 2048;
/// Default output folder.
pub const DEFAULT_OUT: &str = "render";

/// `terrane render` (owner N20).
#[derive(Args, Debug)]
pub struct RenderArgs {
    /// The project file (`.terrane`).
    pub project: PathBuf,
    /// The Camera View node: its id, its label or its type id. Default: the only Camera View.
    #[arg(long)]
    pub node: Option<String>,
    /// Folder for the pictures (created if needed). Default: `render`.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Pixels across the world at which the terrain is evaluated.
    #[arg(long, default_value_t = DEFAULT_RES, value_parser = clap::value_parser!(u32).range(MIN_RES as i64..=MAX_RES as i64))]
    pub res: u32,
    /// Picture width in pixels (overrides the node).
    #[arg(long, value_parser = clap::value_parser!(u32).range(16..=8192))]
    pub width: Option<u32>,
    /// Picture height in pixels (overrides the node).
    #[arg(long, value_parser = clap::value_parser!(u32).range(16..=8192))]
    pub height: Option<u32>,
    /// Rays per pixel (overrides the node).
    #[arg(long, value_enum)]
    pub samples: Option<SamplesArg>,
    /// Which passes to write (overrides the node).
    #[arg(long, value_enum)]
    pub passes: Option<PassesArg>,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// `--samples`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SamplesArg {
    #[value(name = "1")]
    One,
    #[value(name = "4")]
    Four,
    #[value(name = "16")]
    Sixteen,
}

impl SamplesArg {
    /// The node's option id.
    fn option(self) -> &'static str {
        match self {
            SamplesArg::One => "one",
            SamplesArg::Four => "four",
            SamplesArg::Sixteen => "sixteen",
        }
    }
}

/// `--passes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum PassesArg {
    Beauty,
    All,
}

impl PassesArg {
    /// The node's option id.
    fn option(self) -> &'static str {
        match self {
            PassesArg::Beauty => "beauty",
            PassesArg::All => "all",
        }
    }
}

/// Runs `terrane render`: prints the JSON summary.
pub fn main(a: &RenderArgs) -> Result<(), CliError> {
    let reg = registry();
    let setup = Setup::from_flags(&a.flags, &reg)?;
    for n in &setup.notes {
        eprintln!("terrane: {n}");
    }
    let summary = run(a, &setup, &reg)?;
    emit(&format!("{summary}\n"))
}

/// Evaluates the inputs, runs the action, returns the summary.
pub fn run(a: &RenderArgs, setup: &Setup, reg: &Registry) -> Result<Value, CliError> {
    let project = load_project(setup, &a.project)?;
    let id = camera_node(&project, a.node.as_deref())?;
    let doc = project
        .graph
        .nodes
        .get(&id)
        .ok_or_else(|| CliError::Usage(format!("no node with id {}", id.0)))?;
    let node = reg
        .get(&doc.type_id)
        .ok_or_else(|| CliError::Usage(format!("unknown node type `{}`", doc.type_id)))?
        .clone();
    let params = overrides(&doc.params, a);
    let t0 = Instant::now();
    let mut b = backend(&project, setup, id, node.spec(), &params, a.res)?;
    let eval_s = t0.elapsed().as_secs_f64();
    let out = a.out.clone().unwrap_or_else(|| PathBuf::from(DEFAULT_OUT));
    std::fs::create_dir_all(&out)
        .map_err(|e| CliError::Failed(format!("{}: {e}", out.display())))?;
    let started = SystemTime::now();
    let result = setup
        .pool
        .install(|| {
            b.run_action(
                node.as_ref(),
                RENDER_ACTION,
                ViewInfo::default(),
                Some(out.clone()),
            )
        })
        .map_err(|e| match e {
            NodeError::Cancelled => CliError::Cancelled,
            e => CliError::Failed(format!("node {} render: {e}", id.0)),
        })?;
    let ActionResult::FileWritten(first) = result else {
        return Err(CliError::Failed("the render returned no file".into()));
    };
    Ok(json!({
        "node": id.0,
        "res": a.res,
        "out": out.display().to_string(),
        "first": first.display().to_string(),
        "files": written_since(&out, started),
        "seconds": {
            "inputs": eval_s,
            "bake": stat(&b, "bake_seconds"),
            "render": stat(&b, "render_seconds"),
        },
    }))
}

/// The last value of the action's statistic `key`, if it reported one.
fn stat(b: &MemBackend, key: &str) -> Option<f64> {
    b.stats()
        .iter()
        .rev()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
}

/// The Camera View node: `sel` (id, label or type id) or the only node of that type.
fn camera_node(project: &Project, sel: Option<&str>) -> Result<NodeId, CliError> {
    let (id, _) = find_node(&project.graph, sel.unwrap_or(CAMERA_VIEW))?;
    let t = project
        .graph
        .nodes
        .get(&id)
        .map(|n| n.type_id.as_str())
        .unwrap_or_default();
    if t != CAMERA_VIEW {
        return Err(CliError::Usage(format!(
            "node {} is a `{t}`, not a Camera View",
            id.0
        )));
    }
    Ok(id)
}

/// The node's params with the command line's overrides.
fn overrides(p: &Params, a: &RenderArgs) -> Params {
    let mut p = p.clone();
    if let Some(w) = a.width {
        p = p.with("width", ParamValue::Int(w as i64));
    }
    if let Some(h) = a.height {
        p = p.with("height", ParamValue::Int(h as i64));
    }
    if let Some(s) = a.samples {
        p = p.with("samples", ParamValue::Enum(s.option().into()));
    }
    if let Some(s) = a.passes {
        p = p.with("passes", ParamValue::Enum(s.option().into()));
    }
    p
}

/// The action's backend: params, world at `res`, final quality and every connected input
/// evaluated on the whole world.
fn backend(
    project: &Project,
    setup: &Setup,
    id: NodeId,
    spec: &'static terrane_core::spec::NodeSpec,
    params: &Params,
    res: u32,
) -> Result<MemBackend, CliError> {
    let region = project.world.grid_region(res);
    let mut b = MemBackend::new(spec, region)
        .with_world(project.world.clone())
        .with_seed(project.world.seed)
        .with_quality(Quality::Final)
        .with_params(params)
        .map_err(|e| CliError::Failed(format!("node {}: {e}", id.0)))?;
    let snap = GraphSnapshot::new(project.graph.clone(), 0);
    for inp in spec.inputs {
        for (slot, src) in snap.input_slots(id, inp.id) {
            let d = evaluate(project, setup, src, res)?;
            b = b.input_at(inp.id, slot, d);
        }
    }
    Ok(b)
}

/// The files in `dir` named `render_*` and modified at or after `since`, sorted.
fn written_since(dir: &Path, since: SystemTime) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= since)
        })
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("render_"))
        .collect();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::Cli;
    use clap::Parser;

    fn args(v: &[&str]) -> RenderArgs {
        match Cli::try_parse_from(v).unwrap().command {
            crate::Command::Render(a) => a,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_and_overrides() {
        let a = args(&[
            "terrane",
            "render",
            "p.terrane",
            "--width",
            "64",
            "--samples",
            "16",
            "--passes",
            "all",
        ]);
        assert_eq!(a.res, DEFAULT_RES);
        let p = overrides(&Params::new(), &a);
        assert_eq!(p.get("width"), Some(&ParamValue::Int(64)));
        assert_eq!(p.get("samples"), Some(&ParamValue::Enum("sixteen".into())));
        assert_eq!(p.get("passes"), Some(&ParamValue::Enum("all".into())));
        assert!(p.get("height").is_none());
        assert!(Cli::try_parse_from(["terrane", "render", "p", "--width", "8"]).is_err());
        assert!(Cli::try_parse_from(["terrane", "render", "p", "--samples", "2"]).is_err());
    }

    #[test]
    fn lists_new_render_files() {
        let dir = tempfile::tempdir().unwrap();
        let t = SystemTime::now() - std::time::Duration::from_secs(1);
        std::fs::write(dir.path().join("render_beauty.png"), b"x").unwrap();
        std::fs::write(dir.path().join("other.png"), b"x").unwrap();
        assert_eq!(written_since(dir.path(), t), vec!["render_beauty.png"]);
        assert!(written_since(&dir.path().join("none"), t).is_empty());
    }
}
