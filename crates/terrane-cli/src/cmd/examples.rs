//! `terrane examples render` (HL24): renders the example project of every node type into a
//! picture for the node reference.
//!
//! ```text
//! terrane examples render [--examples DIR] [--out DIR] [--res N] [--only TYPE,...]
//! ```
//!
//! The examples are `<type id>.terrane` files in `assets/examples` (one per node type, made by
//! `assets/examples/src/examples.py`). Each names the node and port to show in its document
//! setting `examples.show` (`{"node": id, "port": "height", "backdrop": {"node": id, "port":
//! "height"}}`; the backdrop is optional and lies under paths and points). The result becomes
//! an 8-bit RGBA PNG `<out>/<type id>.png` ([`picture`]): the docs pages under `docs/nodes`
//! show them. Global nodes simulate at `--res` (the build context resolution is set to it), so
//! a picture costs about what its size suggests. Relative file paths in an example are read
//! from the examples folder. A node warning fails an example. Every example is rendered even
//! when one fails; the command then exits 1 and names the failed examples. The pictures are the same bytes on every run (the
//! evaluation is deterministic, the pictures are drawn on one thread with f64 arithmetic).
//!
//! The CI smoke step (`cargo xtask ci`) runs all examples at 128 pixels.

pub mod picture;

use crate::cmd::eval::{eval_error, eval_opts, export_file, load_project};
use crate::{CliError, EvalFlags, Setup, emit, registry};
use clap::{Args, Subcommand};
use picture::Picture;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Instant;
use terrane_core::data::Data;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::graph::{GraphSnapshot, NodeId, PortRef};
use terrane_core::io::common::IoResult;
use terrane_core::io::image_out::write_png_rgba8;
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::region::Region;

/// The document setting that names the shown node and port.
pub const SHOW_SETTING: &str = "examples.show";
/// File extension of the example projects.
const PROJECT_EXT: &str = "terrane";
/// Default folder of the example projects (relative to the working folder).
pub const DEFAULT_EXAMPLES_DIR: &str = "assets/examples";
/// Default folder of the pictures: the node reference.
pub const DEFAULT_OUT_DIR: &str = "docs/nodes/examples";
/// Default picture size in pixels across: large enough to read on a docs page; the 96 pictures
/// take about 11 MB.
pub const DEFAULT_RES: u32 = 256;
/// Smallest `--res`.
const MIN_RES: u32 = 32;
/// Largest `--res` (one tile of the engine; larger pictures would only cost time).
const MAX_RES: u32 = 4096;

/// `terrane examples`.
#[derive(Subcommand, Debug)]
pub enum ExamplesCommand {
    /// Render the example of every node type into a picture for the node reference.
    Render(RenderArgs),
}

/// `terrane examples render`.
#[derive(Args, Debug, Clone)]
pub struct RenderArgs {
    /// The folder of the example projects (`<type id>.terrane`).
    #[arg(long, default_value = DEFAULT_EXAMPLES_DIR)]
    pub examples: PathBuf,
    /// The folder the pictures are written to (`<type id>.png`).
    #[arg(long, default_value = DEFAULT_OUT_DIR)]
    pub out: PathBuf,
    /// Pixels across each picture; Global nodes simulate at this size too.
    #[arg(long, default_value_t = DEFAULT_RES, value_parser = clap::value_parser!(u32).range(i64::from(MIN_RES)..=i64::from(MAX_RES)))]
    pub res: u32,
    /// Only these node types (comma-separated type ids).
    #[arg(long, value_delimiter = ',')]
    pub only: Vec<String>,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// What `examples.show` names: the shown output and an optional backdrop under it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ShowSetting {
    pub node: u64,
    pub port: String,
    #[serde(default)]
    pub backdrop: Option<PortSetting>,
}

/// A node output in [`ShowSetting`].
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct PortSetting {
    pub node: u64,
    pub port: String,
}

impl ShowSetting {
    /// The shown output.
    fn shown(&self) -> PortRef {
        PortRef::new(NodeId(self.node), &self.port)
    }
}

impl PortSetting {
    fn port_ref(&self) -> PortRef {
        PortRef::new(NodeId(self.node), &self.port)
    }
}

/// One rendered example.
#[derive(Debug)]
pub struct Rendered {
    pub type_id: String,
    pub picture: Picture,
    /// The kind of the shown data (`Height`, `Mask`, `Paths`, ...).
    pub kind: String,
}

/// Runs `terrane examples`.
pub fn main(c: &ExamplesCommand) -> Result<(), CliError> {
    match c {
        ExamplesCommand::Render(a) => {
            let reg = registry();
            let setup = Setup::from_flags(&a.flags, &reg)?;
            for n in &setup.notes {
                eprintln!("terrane: {n}");
            }
            let summary = render_all(a, &setup)?;
            emit(&format!("{summary}\n"))?;
            match summary["failed"].as_array() {
                Some(failed) if !failed.is_empty() => Err(CliError::Failed(format!(
                    "{} example(s) failed",
                    failed.len()
                ))),
                _ => Ok(()),
            }
        }
    }
}

/// Renders every chosen example into `a.out`; returns the JSON summary (`failed` lists the
/// examples that did not render, with their errors).
pub fn render_all(a: &RenderArgs, setup: &Setup) -> Result<Value, CliError> {
    let files = example_files(&a.examples, &a.only)?;
    std::fs::create_dir_all(&a.out)
        .map_err(|e| CliError::Failed(format!("{}: {e}", a.out.display())))?;
    let started = Instant::now();
    let (mut written, mut failed) = (Vec::new(), Vec::new());
    for file in &files {
        let t = Instant::now();
        let rendered = render_file(file, a.res, setup)
            .and_then(|r| write_picture(&r, &a.out, setup).map(|()| r));
        match rendered {
            Ok(r) => {
                eprintln!(
                    "terrane: {} ({}) in {:.1} s",
                    r.type_id,
                    r.kind,
                    t.elapsed().as_secs_f64()
                );
                written.push(r.type_id);
            }
            Err(e) => {
                eprintln!("terrane: {}: {e}", file.display());
                failed.push(json!({"example": file.display().to_string(), "error": e.to_string()}));
            }
        }
    }
    Ok(json!({
        "res": a.res,
        "out": a.out.display().to_string(),
        "rendered": written.len(),
        "failed": failed,
        "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
    }))
}

/// The example projects in `dir`, sorted by name; with `only`, just those type ids (each must
/// exist).
pub fn example_files(dir: &Path, only: &[String]) -> Result<Vec<PathBuf>, CliError> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| CliError::Usage(format!("{}: {e}", dir.display())))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == PROJECT_EXT) && p.is_file())
        .collect();
    files.sort();
    if only.is_empty() {
        return Ok(files);
    }
    only.iter()
        .map(|t| {
            files
                .iter()
                .find(|f| example_type(f) == Some(t.as_str()))
                .cloned()
                .ok_or_else(|| {
                    CliError::Usage(format!("no example `{t}.terrane` in {}", dir.display()))
                })
        })
        .collect()
}

/// The node type an example file shows: its file stem (`basic.noise.terrane` -> `basic.noise`).
pub fn example_type(file: &Path) -> Option<&str> {
    file.file_stem().and_then(|s| s.to_str())
}

/// Loads, checks and evaluates one example; returns its picture.
pub fn render_file(file: &Path, res: u32, setup: &Setup) -> Result<Rendered, CliError> {
    let type_id = example_type(file)
        .ok_or_else(|| CliError::Usage(format!("{}: not an example name", file.display())))?
        .to_string();
    let mut project = load_project(setup, file)?;
    if let Some(dir) = file.parent() {
        resolve_files(&mut project, dir);
    }
    let show = show_setting(&project)?;
    check_example(&project, &type_id, &show)?;
    let opts = EvalOpts {
        context_res: res,
        ..eval_opts(&project, setup)
    };
    let region = project.world.grid_region(res);
    let shown = evaluate(setup, &project, &opts, &show.shown(), region)?;
    let backdrop = match &show.backdrop {
        Some(b) => Some(evaluate(setup, &project, &opts, &b.port_ref(), region)?),
        None => None,
    };
    Ok(Rendered {
        type_id,
        kind: shown_kind(&shown),
        picture: draw(&shown, backdrop.as_ref(), &region, sea_shown(&project)),
    })
}

/// The `examples.show` setting of a project.
pub fn show_setting(project: &Project) -> Result<ShowSetting, CliError> {
    let value = project.settings.get(SHOW_SETTING).ok_or_else(|| {
        CliError::Usage(format!(
            "the example has no document setting `{SHOW_SETTING}`"
        ))
    })?;
    serde_json::from_value(value.clone())
        .map_err(|e| CliError::Usage(format!("document setting `{SHOW_SETTING}`: {e}")))
}

/// The example holds a node of its type, and the shown nodes exist.
fn check_example(project: &Project, type_id: &str, show: &ShowSetting) -> Result<(), CliError> {
    if !project.graph.nodes.values().any(|n| n.type_id == type_id) {
        return Err(CliError::Usage(format!(
            "the example of `{type_id}` has no node of that type"
        )));
    }
    let shown = std::iter::once(show.node).chain(show.backdrop.iter().map(|b| b.node));
    for id in shown {
        if !project.graph.nodes.contains_key(&NodeId(id)) {
            return Err(CliError::Usage(format!(
                "document setting `{SHOW_SETTING}` names node {id}, which does not exist"
            )));
        }
    }
    Ok(())
}

/// Relative file paths that name a file next to the example become absolute (the engine reads
/// relative paths from the working folder). The same rule as the app's template loader.
fn resolve_files(project: &mut Project, dir: &Path) {
    for node in project.graph.nodes.values_mut() {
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

/// Evaluates one output on the whole world. A node warning fails the example: an example
/// shows its node working as meant.
fn evaluate(
    setup: &Setup,
    project: &Project,
    opts: &EvalOpts,
    target: &PortRef,
    region: Region,
) -> Result<Data, CliError> {
    let snap = GraphSnapshot::new(project.graph.clone(), 0);
    let out = tiled::evaluate(
        &setup.exec,
        &snap,
        target,
        region,
        opts,
        &TiledOpts::default(),
        &CancelToken::new(),
    );
    let data = out.result.map_err(eval_error)?;
    if out.report.warnings.is_empty() {
        return Ok(data);
    }
    let warnings: Vec<String> = out
        .report
        .warnings
        .iter()
        .map(|(node, w)| format!("node {}: {w}", node.0))
        .collect();
    Err(CliError::Failed(format!(
        "node warnings: {}",
        warnings.join("; ")
    )))
}

/// The kind of the shown data for messages: the field kind, else the data kind.
fn shown_kind(data: &Data) -> String {
    match data {
        Data::Field(f) => format!("{:?}", f.kind),
        Data::Paths(_) => "Paths".into(),
        Data::Points(_) => "Points".into(),
        Data::Masks(_) => "Masks".into(),
    }
}

/// The sea level to draw heights against: the world's, where the world's height range reaches
/// below it (coast and island worlds); `None` where all of the range is land.
fn sea_shown(project: &Project) -> Option<f32> {
    let world = &project.world;
    (world.height_range.0 < world.sea_level).then_some(world.sea_level)
}

/// The picture of the shown data, with paths and points drawn over the backdrop.
fn draw(shown: &Data, backdrop: Option<&Data>, region: &Region, sea: Option<f32>) -> Picture {
    match shown {
        Data::Field(f) => Picture::of_field(f, sea),
        Data::Masks(m) => Picture::of_masks(m, region),
        Data::Paths(p) => {
            let mut pic = backdrop_picture(backdrop, region, sea);
            pic.draw_paths(p, region);
            pic
        }
        Data::Points(p) => {
            let mut pic = backdrop_picture(backdrop, region, sea);
            pic.draw_points(p, region);
            pic
        }
    }
}

fn backdrop_picture(backdrop: Option<&Data>, region: &Region, sea: Option<f32>) -> Picture {
    match backdrop {
        Some(Data::Field(f)) => Picture::of_field(f, sea),
        _ => Picture::filled(region.w, region.h, picture::PAPER),
    }
}

/// Encodes the picture as PNG and writes `<out>/<type id>.png` on an IO thread.
fn write_picture(r: &Rendered, out: &Path, setup: &Setup) -> Result<(), CliError> {
    let path = out.join(format!("{}.png", r.type_id));
    export_file(setup, &path, || png_bytes(&r.picture))?;
    Ok(())
}

/// The picture as 8-bit RGBA PNG bytes.
fn png_bytes(p: &Picture) -> IoResult<Vec<u8>> {
    let mut bytes = Vec::new();
    write_png_rgba8(&mut bytes, p.width, p.height, &p.rgba)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The examples folder of the repository.
    fn examples_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/examples")
    }

    fn cpu_setup() -> Setup {
        Setup::cpu(&registry(), 2).expect("CPU setup")
    }

    /// The type ids of every pack, without the trial and fixture nodes (feature `trial-nodes`),
    /// which are test nodes and have no example.
    fn product_type_ids() -> BTreeSet<String> {
        let mut trial = terrane_core::registry::Registry::new();
        terrane_pack_trial::register(&mut trial);
        let ids = |r: &terrane_core::registry::Registry| -> BTreeSet<String> {
            r.iter().map(|n| n.spec().type_id.to_string()).collect()
        };
        ids(&registry()).difference(&ids(&trial)).cloned().collect()
    }

    #[test]
    fn every_registered_node_type_has_exactly_one_example() {
        let files = example_files(&examples_dir(), &[]).expect("examples folder");
        let found: BTreeSet<String> = files
            .iter()
            .filter_map(|f| example_type(f).map(str::to_string))
            .collect();
        assert_eq!(found.len(), files.len(), "two files for one type");
        let registered = product_type_ids();
        let missing: Vec<_> = registered.difference(&found).collect();
        let unknown: Vec<_> = found.difference(&registered).collect();
        assert!(
            missing.is_empty(),
            "node types without an example: {missing:?}"
        );
        assert!(
            unknown.is_empty(),
            "examples of unknown node types: {unknown:?}"
        );
    }

    #[test]
    fn every_example_names_a_shown_output_and_holds_its_node_type() {
        let setup = cpu_setup();
        let reg = registry();
        for file in example_files(&examples_dir(), &[]).expect("examples folder") {
            let type_id = example_type(&file).expect("type id");
            let project = load_project(&setup, &file).expect("example loads");
            let show = show_setting(&project).expect("show setting");
            check_example(&project, type_id, &show).expect("example is consistent");
            let node = &project.graph.nodes[&NodeId(show.node)];
            let spec = reg.spec(&node.type_id).expect("registered type");
            assert!(
                spec.output(&show.port).is_some(),
                "{type_id}: no output `{}`",
                show.port
            );
        }
    }

    #[test]
    fn every_docs_page_shows_the_pictures_of_its_nodes() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/nodes");
        for type_id in product_type_ids() {
            let picture = docs.join("examples").join(format!("{type_id}.png"));
            assert!(picture.is_file(), "no picture {}", picture.display());
            let pack = type_id.split('.').next().expect("pack prefix");
            let page = std::fs::read_to_string(docs.join(format!("{pack}.md"))).expect("docs page");
            let link = format!("](examples/{type_id}.png)");
            assert!(
                page.contains(&link),
                "docs/nodes/{pack}.md does not show {type_id}"
            );
        }
    }

    #[test]
    fn pictures_are_the_same_bytes_twice() {
        let only = [
            "basic.noise",
            "erosion.hydraulic_erosion",
            "path.path",
            "life.mask_collector",
        ]
        .map(String::from);
        let files = example_files(&examples_dir(), &only).expect("examples");
        for file in files {
            // two setups: no cache shared between the runs
            let first = render_file(&file, 64, &cpu_setup()).expect("renders");
            let second = render_file(&file, 64, &cpu_setup()).expect("renders");
            assert_eq!(
                png_bytes(&first.picture).expect("PNG"),
                png_bytes(&second.picture).expect("PNG"),
                "{}",
                file.display()
            );
            assert_eq!((first.picture.width, first.picture.height), (64, 64));
        }
    }

    #[test]
    fn a_missing_show_setting_is_a_clear_error() {
        let project = Project::new("x");
        let e = show_setting(&project).unwrap_err().to_string();
        assert!(e.contains(SHOW_SETTING), "{e}");
    }

    #[test]
    fn an_unknown_only_type_is_a_usage_error() {
        let e = example_files(&examples_dir(), &["basic.nothing".into()]).unwrap_err();
        assert!(matches!(e, CliError::Usage(_)), "{e}");
    }

    #[test]
    fn render_all_writes_one_picture_per_example() {
        let out = tempfile::tempdir().expect("temp dir");
        let args = RenderArgs {
            examples: examples_dir(),
            out: out.path().to_path_buf(),
            res: 48,
            only: vec!["basic.blur".into(), "path.region_mask".into()],
            flags: EvalFlags::default(),
        };
        let summary = render_all(&args, &cpu_setup()).expect("renders");
        assert_eq!(summary["rendered"], 2, "{summary}");
        assert!(out.path().join("basic.blur.png").is_file());
        assert!(out.path().join("path.region_mask.png").is_file());
    }
}
