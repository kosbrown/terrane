//! `terrane eval`: evaluate one node output of a project to a file, plus a hillshade of height
//! outputs, or run a node action (plan 5 "CLI"). Owner: E9.
//!
//! ```text
//! terrane eval <project> --node <id|label>[:port] [--port P] --res N --out FILE
//!              [--hillshade FILE | --no-hillshade] [--norm world|measured]
//! terrane eval <project> --action <node>:<action> --out DIR [--res N]
//! ```
//!
//! Output by extension and kind: `.png` = 16-bit grey for height (world height range, or the
//! measured range with `--norm measured`), mask (0..1) and scalar (measured range), 8-bit RGBA
//! for colour; `.exr` = every channel as f32; `.svg` for paths; `.csv`/`.ply` for points. A
//! mask set (`Masks` output) is written as one multi-channel `.exr` (plan 5 "Formats": OpenEXR
//! for height + masks), one f32 channel per mask key named by the key (`snow`,
//! `user.species.pine`, ...). The request covers the whole world at `--res` pixels across; above
//! 4096 it runs in tiles. Files are written north first (row 0 = north).
//!
//! 16-bit PNG values are clamped to the PNG's value range (the world height range for height
//! with `--norm world`, 0..1 for masks). When any pixel was clamped, a warning with the count
//! goes to stderr and the JSON summary has `"clipped"`.
//!
//! Threads (plan 2.9): every evaluation runs on the setup's one executor and evaluation pool;
//! the project is read on an IO thread (`Project::load_on`); encoders run inside the evaluation
//! pool and the bytes are written by an IO thread (`export_job`); points are streamed to their
//! file by an IO-thread job.

use crate::{CliError, Setup};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use terrane_core::ctx::{MemBackend, ViewInfo};
use terrane_core::data::Data;
use terrane_core::eval::request::{
    CancelToken, DEFAULT_CONTEXT_RES, EvalError, EvalOpts, NodeStatus,
};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::common::{IoError, IoResult, Norm, export_job, wait_export};
use terrane_core::io::image_out::{
    ExrPrecision, FieldEncoding, SvgStyle, encode_field, f32_from_field, write_exr,
    write_png_gray8, write_svg_paths,
};
use terrane_core::io::points_out::{write_points_csv, write_points_ply};
use terrane_core::maskset::MaskSet;
use terrane_core::node::{ActionResult, Node};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_core::spec::{ActionSpec, NodeSpec};
use terrane_core::world::WorldInfo;

/// Largest `--res` (the PNG and EXR single-file cap of plan 5).
pub const MAX_RES: u32 = 16_384;
/// Smallest `--res`.
pub const MIN_RES: u32 = 16;

/// How height is mapped to 16-bit PNG values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum NormMode {
    /// The world height range (plan 5: fixed world range, the default); heights outside it
    /// are clipped, with a warning.
    #[default]
    World,
    /// The measured min..max of the result (never clips).
    Measured,
}

/// Arguments of `terrane eval`.
#[derive(Args, Debug, Clone)]
pub struct EvalArgs {
    /// The project file (`.terrane`).
    pub project: PathBuf,
    /// The node: its id, its label or its type id (when unique), optionally `:port`.
    #[arg(long, required_unless_present = "action")]
    pub node: Option<String>,
    /// The output port (default: the node's first output).
    #[arg(long)]
    pub port: Option<String>,
    /// Pixels across the world.
    #[arg(long, default_value_t = 1024, value_parser = clap::value_parser!(u32).range(MIN_RES as i64..=MAX_RES as i64))]
    pub res: u32,
    /// Output file (`.png`, `.exr`, `.svg`, `.csv`, `.ply`); with `--action` a folder.
    ///
    /// A mask set (a `Masks` output) is written as one multi-channel `.exr`: one f32 channel
    /// per mask key, named by the key.
    #[arg(long)]
    pub out: PathBuf,
    /// Run a node action instead: `<node>:<action id>`; the result is printed as JSON.
    #[arg(long, value_name = "NODE:ACTION")]
    pub action: Option<String>,
    /// Hillshade file of a height output (default: `<out stem>.hillshade.png`).
    #[arg(long, conflicts_with = "no_hillshade")]
    pub hillshade: Option<PathBuf>,
    /// Do not write the hillshade.
    #[arg(long)]
    pub no_hillshade: bool,
    /// How height maps to 16-bit PNG values: `world` or `measured`.
    ///
    /// `world` (default) maps the project's world height range to 0..65535, so the same height
    /// gives the same PNG value in every file; heights outside that range are clipped to its
    /// ends, and terrane prints a warning with the number of clipped pixels. `measured` maps
    /// the result's own min..max to 0..65535 (nothing is clipped; the range is in the JSON
    /// summary as `range`). Has no effect on masks (always 0..1), on scalars (always measured)
    /// or on `.exr` files, which keep the values as stored.
    #[arg(long, value_enum, default_value_t = NormMode::World)]
    pub norm: NormMode,
    #[command(flatten)]
    pub flags: crate::EvalFlags,
}

/// Runs `terrane eval`; returns the JSON summary printed on stdout.
pub fn run(a: &EvalArgs, setup: &Setup, reg: &Arc<Registry>) -> Result<Value, CliError> {
    let project = load_project(setup, &a.project)?;
    match &a.action {
        Some(act) => run_action(a, act, &project, setup, reg),
        None => {
            let sel = a
                .node
                .as_deref()
                .ok_or_else(|| CliError::Usage("give --node or --action".into()))?;
            run_eval(a, sel, &project, setup, reg)
        }
    }
}

/// Loads a project file on an IO thread of `setup`; load warnings go to stderr. Files kept
/// next to the project are found from any working folder (`Project::resolve_files_next_to`).
pub fn load_project(setup: &Setup, path: &Path) -> Result<Project, CliError> {
    let loaded = Project::load_on(&setup.io, path.to_path_buf())
        .wait()
        .map_err(|e| CliError::Failed(format!("{}: {e}", path.display())))?
        .map_err(|e| CliError::Usage(format!("{}: {e}", path.display())))?;
    for w in &loaded.report.warnings {
        eprintln!("terrane: {}: {w}", path.display());
    }
    for p in &loaded.report.resource_problems {
        eprintln!("terrane: {}: {p:?}", path.display());
    }
    let mut project = loaded.project;
    resolve_files_next_to(&mut project, path);
    Ok(project)
}

/// Relative file parameters that name a file next to the project file at `path` become
/// absolute, so the result does not depend on the working folder.
pub fn resolve_files_next_to(project: &mut Project, path: &Path) {
    if let Some(dir) = path.parent() {
        project.resolve_files_next_to(dir);
    }
}

/// Finds a node by id, label or type id, with an optional `:port` suffix. A label or type id
/// must name exactly one node.
pub fn find_node(doc: &GraphDoc, sel: &str) -> Result<(NodeId, Option<String>), CliError> {
    let (name, port) = match sel.rsplit_once(':') {
        Some((n, p)) if !p.is_empty() && !n.is_empty() => (n, Some(p.to_string())),
        _ => (sel, None),
    };
    if let Ok(id) = name.parse::<u64>() {
        if doc.nodes.contains_key(&NodeId(id)) {
            return Ok((NodeId(id), port));
        }
        return Err(CliError::Usage(format!("no node with id {id}")));
    }
    let by_label: Vec<NodeId> = doc
        .nodes
        .iter()
        .filter(|(_, n)| n.label.as_deref() == Some(name))
        .map(|(id, _)| *id)
        .collect();
    let found = if by_label.is_empty() {
        doc.nodes
            .iter()
            .filter(|(_, n)| n.type_id == name)
            .map(|(id, _)| *id)
            .collect()
    } else {
        by_label
    };
    match found.as_slice() {
        [one] => Ok((*one, port)),
        [] => Err(CliError::Usage(format!(
            "no node `{name}` (give an id, a label or a type id)"
        ))),
        many => Err(CliError::Usage(format!(
            "`{name}` names {} nodes ({}); give an id",
            many.len(),
            many.iter()
                .map(|i| i.0.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// The output port to evaluate: the asked one (checked against the spec) or the first output.
pub fn pick_port(
    reg: &Registry,
    doc: &GraphDoc,
    id: NodeId,
    asked: Option<&str>,
) -> Result<String, CliError> {
    let n = doc
        .nodes
        .get(&id)
        .ok_or_else(|| CliError::Usage(format!("no node with id {}", id.0)))?;
    let spec = reg.spec(&n.type_id).ok_or_else(|| {
        CliError::Usage(format!(
            "node {} has the unknown type `{}` (missing pack?)",
            id.0, n.type_id
        ))
    })?;
    match asked {
        Some(p) if spec.output(p).is_some() => Ok(p.to_string()),
        Some(p) => Err(CliError::Usage(format!(
            "node {} ({}) has no output `{p}`; outputs: {}",
            id.0,
            n.type_id,
            spec.outputs
                .iter()
                .map(|o| o.id)
                .collect::<Vec<_>>()
                .join(", ")
        ))),
        None => spec
            .outputs
            .first()
            .map(|o| o.id.to_string())
            .ok_or_else(|| CliError::Usage(format!("node {} has no outputs", id.0))),
    }
}

/// Evaluation options of the CLI: final quality, the project's world and resources, the setup's
/// threads and backend.
pub fn eval_opts(project: &Project, setup: &Setup) -> EvalOpts {
    EvalOpts {
        world: project.world.clone(),
        resources: project.resource_table(),
        threads: Some(setup.threads),
        compute: setup.compute.clone(),
        ..EvalOpts::build(DEFAULT_CONTEXT_RES)
    }
}

/// Evaluates `target` on the whole world at `res` pixels across (tiled above 4096). With a GPU,
/// the kernels of the nodes the request reaches are self-tested first ([`selftest_kernels`]).
/// Runs on the setup's executor, whose engine holds the node registry.
pub fn evaluate(
    project: &Project,
    setup: &Setup,
    target: &PortRef,
    res: u32,
) -> Result<Data, CliError> {
    selftest_kernels(project, setup, target.node);
    evaluate_with(
        setup,
        project,
        &eval_opts(project, setup),
        target,
        res,
        true,
    )
}

/// [`evaluate`] with given options and no self-test, on the setup's one executor (its engine,
/// cache, evaluation pool and GPU lane); `report` prints notices and warnings.
fn evaluate_with(
    setup: &Setup,
    project: &Project,
    opts: &EvalOpts,
    target: &PortRef,
    res: u32,
    report: bool,
) -> Result<Data, CliError> {
    let exec = &*setup.exec;
    let snap = GraphSnapshot::new(project.graph.clone(), 0);
    let region = project.world.grid_region(res);
    let out = tiled::evaluate(
        exec,
        &snap,
        target,
        region,
        opts,
        &TiledOpts::default(),
        &CancelToken::new(),
    );
    if report {
        setup
            .gpu_hits
            .fetch_add(out.report.gpu_cache_hits as u64, Ordering::Relaxed);
        for n in &out.report.notices {
            eprintln!("terrane: {n}");
        }
        for n in &out.report.gpu_notices {
            eprintln!("terrane: GPU: {n:?}");
        }
        for (node, w) in &out.report.warnings {
            eprintln!("terrane: node {}: {w}", node.0);
        }
        // "Blocked by node N" alone does not say what went wrong: name the failed nodes' errors.
        if out.result.is_err() {
            for (node, s) in &out.report.status {
                if let NodeStatus::Error(msg) = s {
                    eprintln!("terrane: node {} failed: {msg}", node.0);
                }
            }
        }
    }
    out.result.map_err(eval_error)
}

/// Pixels across the world of the interim kernel self-test.
pub const SELFTEST_RES: u32 = 128;

/// The outcome of one kernel self-test.
#[derive(Clone, Debug, PartialEq)]
pub enum SelftestOutcome {
    /// Every kernel output is within its tolerance of the CPU reference.
    Passed,
    /// The GPU run failed or an output is out of tolerance.
    Failed(String),
    /// The node could not be evaluated on the CPU either (nothing stored).
    Untested(String),
}

/// Interim kernel self-test (plan 2.10: a node runs on the GPU only when its kernel "passed the
/// self-test on this adapter and driver"), until GP2 writes the real one: `terrane-gpu`'s
/// `selftest` is still a stub, so without this no kernel would ever be planned on the GPU.
///
/// For every node of `target`'s upstream (and `target` itself) whose type has an attached kernel
/// not yet tested by this setup, the kernel's outputs are evaluated at [`SELFTEST_RES`] on the
/// CPU and on the GPU (strict, a fresh GPU session) and compared with each output's `GpuTol`.
/// The result is stored through `setup.selftest`; one line per kernel goes to stderr. Does
/// nothing without a GPU setup, a store or a usable adapter. Returns the outcomes by type id.
/// The self-test's steps stay in the cache: below the S of a Global node they are the
/// request's steps, which then come from the cache (counted as `gpu_cache_hits`, not as jobs).
pub fn selftest_kernels(
    project: &Project,
    setup: &Setup,
    target: NodeId,
) -> Vec<(String, SelftestOutcome)> {
    use terrane_core::gpu::types::SelfTest;
    let mut done = Vec::new();
    let (Some(gs), Some(store)) = (&setup.compute, &setup.selftest) else {
        return done;
    };
    if gs.kernels.is_empty() || !gs.executor.caps().usable() {
        return done;
    }
    let mut nodes = project.graph.upstream(target);
    nodes.insert(target);
    let cpu_opts = EvalOpts {
        compute: None,
        ..eval_opts(project, setup)
    };
    let gpu_opts = strict_gpu_opts(project, setup, gs);
    for id in nodes {
        let Some(doc) = project.graph.nodes.get(&id) else {
            continue;
        };
        let Some(k) = gs.kernels.lookup(&doc.type_id) else {
            continue;
        };
        let ks = k.spec();
        // A test needs the results of all nodes before this one, on the CPU and on the GPU: with
        // a large graph that took longer than the build.
        if gs.executor.selftest(ks.type_id, ks.kernel_version) != SelfTest::Pending {
            continue;
        }
        {
            let mut tested = setup.selftested.lock().unwrap_or_else(|p| p.into_inner());
            if !tested.insert(ks.type_id.to_string()) {
                continue;
            }
        }
        // Passed for the run, so the planner puts the node on the GPU; replaced below.
        store(ks.type_id, ks.kernel_version, SelfTest::Passed);
        let outcome = compare_kernel_outputs(project, setup, id, ks.outputs, &cpu_opts, &gpu_opts);
        record(store, ks.type_id, ks.kernel_version, &outcome);
        done.push((ks.type_id.to_string(), outcome));
    }
    done
}

/// Evaluation options that run attached kernels on the GPU in a fresh session, with GPU
/// errors as failures (strict).
fn strict_gpu_opts(
    project: &Project,
    setup: &Setup,
    gs: &terrane_core::gpu::types::GpuSetup,
) -> EvalOpts {
    use terrane_core::gpu::types::{ComputePolicy, GpuSetup};
    EvalOpts {
        compute: Some(
            GpuSetup::new(
                gs.executor.clone(),
                gs.kernels.clone(),
                ComputePolicy::GpuPreferred,
                gs.cost.clone(),
            )
            .with_strict(true),
        ),
        ..eval_opts(project, setup)
    }
}

/// Evaluates every field output of node `id` at [`SELFTEST_RES`] on the CPU and on the GPU and
/// compares them with the output's tolerance. The first problem decides the outcome.
fn compare_kernel_outputs(
    project: &Project,
    setup: &Setup,
    id: NodeId,
    outputs: &[terrane_core::gpu::types::GpuOutput],
    cpu_opts: &EvalOpts,
    gpu_opts: &EvalOpts,
) -> SelftestOutcome {
    let span = project.world.height_span();
    for o in outputs {
        let t = PortRef::new(id, o.id);
        let cpu = match evaluate_with(setup, project, cpu_opts, &t, SELFTEST_RES, false) {
            Ok(Data::Field(f)) => f,
            Ok(_) => continue,
            Err(e) => return SelftestOutcome::Untested(format!("`{}` on the CPU: {e}", o.id)),
        };
        let gpu = match evaluate_with(setup, project, gpu_opts, &t, SELFTEST_RES, false) {
            Ok(Data::Field(f)) => f,
            Ok(_) => return SelftestOutcome::Failed(format!("`{}` is not a field", o.id)),
            Err(e) => return SelftestOutcome::Failed(format!("`{}`: {e}", o.id)),
        };
        let rep = o.tol.compare(cpu.data(), gpu.data(), o.scale.value(span));
        if !rep.pass || cpu.data().len() != gpu.data().len() {
            return SelftestOutcome::Failed(format!("`{}` out of tolerance: {rep:?}", o.id));
        }
    }
    SelftestOutcome::Passed
}

/// Stores the self-test result of a kernel and writes its line to stderr.
fn record(
    store: &crate::SelftestStore,
    type_id: &str,
    kernel_version: u32,
    outcome: &SelftestOutcome,
) {
    use terrane_core::gpu::types::SelfTest;
    let (result, line) = match outcome {
        SelftestOutcome::Passed => (SelfTest::Passed, "passed".to_string()),
        SelftestOutcome::Failed(why) => (SelfTest::Failed, format!("failed ({why}); CPU")),
        SelftestOutcome::Untested(why) => (SelfTest::Pending, format!("not run ({why})")),
    };
    store(type_id, kernel_version, result);
    eprintln!("terrane: GPU self-test of `{type_id}` v{kernel_version}: {line}");
}

/// Maps an evaluation error to a CLI error (cancel = exit 2).
pub fn eval_error(e: EvalError) -> CliError {
    if e.is_cancelled() {
        CliError::Cancelled
    } else {
        CliError::Failed(e.to_string())
    }
}

/// The file format of an output path, by extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutFormat {
    Png,
    Exr,
    Svg,
    Csv,
    Ply,
}

impl OutFormat {
    /// The format of `path` by its extension (any case).
    pub fn of(path: &Path) -> Result<Self, CliError> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" => Ok(Self::Png),
            "exr" => Ok(Self::Exr),
            "svg" => Ok(Self::Svg),
            "csv" => Ok(Self::Csv),
            "ply" => Ok(Self::Ply),
            _ => Err(CliError::Usage(format!(
                "{}: unknown output format (use .png, .exr, .svg, .csv or .ply)",
                path.display()
            ))),
        }
    }
}

/// Encodes a field for a raster format: PNG 16-bit grey (height through the world range or the
/// measured range, mask 0..1, scalar measured), PNG 8-bit RGBA for colour (ordered dither), EXR
/// f32 for any field. (The CLI itself encodes in the pool through [`raster_encoding`] and
/// [`export_file`]; this one-call form is for tests.)
#[cfg(test)]
pub fn encode_raster(
    f: &Field,
    fmt: OutFormat,
    world: &WorldInfo,
    norm: NormMode,
) -> Result<Vec<u8>, CliError> {
    let enc = raster_encoding(f, fmt, world, norm)?;
    encode_field(f, enc).map_err(io_error)
}

/// The encoding [`encode_raster`] uses for `f` (scans the field for a measured range).
pub fn raster_encoding(
    f: &Field,
    fmt: OutFormat,
    world: &WorldInfo,
    norm: NormMode,
) -> Result<FieldEncoding, CliError> {
    Ok(match (fmt, f.kind) {
        (OutFormat::Exr, _) => FieldEncoding::Exr {
            precision: ExrPrecision::F32,
        },
        (OutFormat::Png, FieldKind::Color) => FieldEncoding::PngRgba8 { dither: true },
        (OutFormat::Png, FieldKind::Height) => FieldEncoding::Png16 {
            norm: match norm {
                NormMode::World => Norm::new(world.height_range.0, world.height_range.1),
                NormMode::Measured => Norm::measured(f, 0),
            },
        },
        (OutFormat::Png, FieldKind::Mask) => FieldEncoding::Png16 { norm: Norm::unit() },
        (OutFormat::Png, FieldKind::Scalar) => FieldEncoding::Png16 {
            norm: Norm::measured(f, 0),
        },
        (OutFormat::Png, k) => {
            return Err(CliError::Usage(format!(
                "a {k:?} field cannot be written as PNG; use .exr"
            )));
        }
        (other, k) => {
            return Err(CliError::Usage(format!(
                "a {k:?} field cannot be written as {other:?}; use .png or .exr"
            )));
        }
    })
}

/// An IO error as a CLI error (exit code 1).
pub fn io_error(e: IoError) -> CliError {
    CliError::Failed(e.to_string())
}

/// Encodes with `encode` inside the setup's evaluation pool, writes the bytes to `path` on one
/// of its IO threads (atomically) and waits; returns the bytes written (plan 2.9 `export_job`).
pub fn export_file(
    setup: &Setup,
    path: &Path,
    encode: impl FnOnce() -> IoResult<Vec<u8>> + Send,
) -> Result<u64, CliError> {
    let t = export_job(&setup.pool, &setup.io, path.to_path_buf(), encode).map_err(io_error)?;
    wait_export(t).map_err(io_error)
}

/// Runs `job` on an IO thread of the setup and waits for its result.
fn on_io<R: Send + 'static>(
    setup: &Setup,
    job: impl FnOnce() -> IoResult<R> + Send + 'static,
) -> Result<R, CliError> {
    setup
        .io
        .submit(job)
        .wait()
        .map_err(|e| CliError::Failed(format!("IO job failed: {e}")))?
        .map_err(io_error)
}

/// Pixels of a field whose values a 16-bit PNG clamped to its value range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clipped {
    /// Pixels outside `lo..=hi` (NaN is not counted: it is written as 0, not clipped).
    pub count: u64,
    /// Pixels of the field.
    pub total: u64,
    /// The PNG's value range.
    pub lo: f32,
    pub hi: f32,
    /// The measured range of the field (finite values; `lo..hi` when there are none).
    pub min: f32,
    pub max: f32,
}

impl Clipped {
    /// The JSON form (`count`, `total`, `png_range`, `range`).
    pub fn to_json(self) -> Value {
        json!({
            "count": self.count,
            "total": self.total,
            "png_range": [self.lo, self.hi],
            "range": [self.min, self.max],
        })
    }
}

/// Counts the pixels of channel 0 of `f` that the PNG encoding `enc` clamps (values below `lo`
/// or above `hi` of its [`Norm`]). `None` for encodings that keep the values (EXR, TIFF f32)
/// or are not counted (8-bit colour, which clamps to 0..1 silently) and when nothing was
/// clamped.
pub fn clipped_pixels(f: &Field, enc: FieldEncoding) -> Option<Clipped> {
    let norm = match enc {
        FieldEncoding::Png16 { norm }
        | FieldEncoding::Png8 { norm, .. }
        | FieldEncoding::TiffU16 { norm } => norm,
        _ => return None,
    };
    let ch = usize::from(f.channels.max(1));
    let (mut count, mut total) = (0u64, 0u64);
    let (mut min, mut max) = (f32::INFINITY, f32::NEG_INFINITY);
    for &v in f.data().iter().step_by(ch) {
        total += 1;
        if v < norm.lo || v > norm.hi {
            count += 1;
        }
        if v.is_finite() {
            min = min.min(v);
            max = max.max(v);
        }
    }
    if count == 0 {
        return None;
    }
    if min > max {
        (min, max) = (norm.lo, norm.hi);
    }
    Some(Clipped {
        count,
        total,
        lo: norm.lo,
        hi: norm.hi,
        min,
        max,
    })
}

/// The stderr warning for clipped PNG values (one line).
pub fn clipped_warning(path: &Path, kind: FieldKind, norm: NormMode, c: &Clipped) -> String {
    let pct = c.count as f64 * 100.0 / c.total.max(1) as f64;
    let (range, unit, hint) = match (kind, norm) {
        (FieldKind::Height, NormMode::World) => (
            "the world height range",
            " m",
            "use --norm measured, widen the world height range, or write .exr to keep them",
        ),
        (FieldKind::Height, _) => ("the PNG value range", " m", "write .exr to keep them"),
        _ => ("the PNG value range", "", "write .exr to keep them"),
    };
    format!(
        "terrane: warning: {}: {} of {} pixels ({pct:.2} %) lie outside {range} {}..{}{unit} and \
         were clipped (values {}..{}{unit}); {hint}",
        path.display(),
        c.count,
        c.total,
        c.lo,
        c.hi,
        c.min,
        c.max
    )
}

/// What [`write_data`] wrote, besides the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Written {
    /// Pixels a PNG clamped to its value range (a warning was printed).
    pub clipped: Option<Clipped>,
    /// The EXR channels of a mask set, in file order, with their measured ranges.
    pub channels: Vec<(String, Option<(f32, f32)>)>,
    /// Pixels across and down of a raster (mask set) file.
    pub size: Option<(u32, u32)>,
}

/// EXR channel suffixes of a field with more than one channel.
fn channel_suffixes(f: &Field) -> Result<&'static [&'static str], CliError> {
    Ok(match (f.kind, f.channels) {
        (_, 1) => &[""],
        (_, 2) => &[".X", ".Y"],
        (_, 3) => &[".R", ".G", ".B"],
        (_, 4) => &[".R", ".G", ".B", ".A"],
        (_, n) => {
            return Err(CliError::Failed(format!(
                "a mask set field has {n} channels"
            )));
        }
    })
}

/// The channels of the multi-channel EXR of a mask set: one per key (`<key>`, or
/// `<key>.R`... for a field of several channels), sorted by channel name as OpenEXR stores them
/// (file order), values north first. Every map must cover the same region. An empty set is
/// refused.
pub fn maskset_channels(m: &MaskSet) -> Result<Vec<(String, Vec<f32>)>, CliError> {
    let mut first: Option<&Field> = None;
    let mut out = Vec::new();
    for (key, f) in &m.maps {
        match first {
            None => first = Some(f),
            Some(a) if a.region != f.region => {
                return Err(CliError::Failed(format!(
                    "mask set: `{key}` covers {}x{} px at {:?} m, the first map {}x{} px at \
                     {:?} m; cannot write one file",
                    f.w(),
                    f.h(),
                    f.region.origin,
                    a.w(),
                    a.h(),
                    a.region.origin,
                )));
            }
            Some(_) => {}
        }
        for (c, suffix) in channel_suffixes(f)?.iter().enumerate() {
            let vals = f32_from_field(f, c as u8).map_err(io_error)?;
            out.push((format!("{key}{suffix}"), vals));
        }
    }
    if out.is_empty() {
        return Err(CliError::Failed(
            "the mask set is empty: nothing to write".into(),
        ));
    }
    // OpenEXR stores channels sorted by name; key order alone differs from that for fields of
    // several channels (`user.a.R` sorts before `user.a.b`).
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Encodes a mask set as one losslessly compressed (RLE) f32 OpenEXR with one channel per key
/// (see [`maskset_channels`]).
pub fn encode_maskset_exr(m: &MaskSet) -> Result<Vec<u8>, CliError> {
    let chans = maskset_channels(m)?;
    let (w, h) = m
        .maps
        .values()
        .next()
        .map(|f| (f.w(), f.h()))
        .ok_or_else(|| CliError::Failed("the mask set is empty: nothing to write".into()))?;
    let refs: Vec<(&str, &[f32])> = chans
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_slice()))
        .collect();
    let mut out = Cursor::new(Vec::new());
    write_exr(&mut out, w, h, &refs, ExrPrecision::F32).map_err(io_error)?;
    Ok(out.into_inner())
}

/// Writes an evaluated value to `path` in the format of its extension: rasters and SVG are
/// encoded in the setup's evaluation pool and written by an IO thread; points are streamed to
/// the file by an IO thread. A mask set goes to one multi-channel EXR. Clipped PNG values are
/// counted and reported on stderr.
pub fn write_data(
    d: &Data,
    path: &Path,
    world: &WorldInfo,
    norm: NormMode,
    setup: &Setup,
) -> Result<Written, CliError> {
    let fmt = OutFormat::of(path)?;
    match (d, fmt) {
        (Data::Field(f), OutFormat::Png | OutFormat::Exr) => Ok(Written {
            clipped: write_raster(f, fmt, path, world, norm, setup)?,
            ..Written::default()
        }),
        (Data::Masks(m), OutFormat::Exr) => {
            let bytes = setup.pool.install(|| encode_maskset_exr(m))?;
            export_file(setup, path, move || Ok(bytes))?;
            let mut channels = Vec::new();
            for (key, f) in &m.maps {
                for (c, suffix) in channel_suffixes(f)?.iter().enumerate() {
                    channels.push((format!("{key}{suffix}"), f.min_max(c as u8)));
                }
            }
            // the order of the file (see `maskset_channels`)
            channels.sort_by(|a, b| a.0.cmp(&b.0));
            let size = m.maps.values().next().map(|f| (f.w(), f.h()));
            Ok(Written {
                channels,
                size,
                ..Written::default()
            })
        }
        (Data::Paths(p), OutFormat::Svg) => {
            let style = SvgStyle {
                stroke_width: world.rect.size().x / 1024.0,
                ..SvgStyle::default()
            };
            let rect = world.rect;
            export_file(setup, path, || {
                let mut buf = Vec::new();
                write_svg_paths(&mut buf, p, rect, &style)?;
                Ok(buf)
            })
            .map(|_| Written::default())
        }
        (Data::Points(p), OutFormat::Csv | OutFormat::Ply) => {
            let (p, path) = (p.clone(), path.to_path_buf());
            on_io(setup, move || {
                if fmt == OutFormat::Csv {
                    write_points_csv(&path, &p)
                } else {
                    write_points_ply(&path, &p)
                }
            })
            .map(|_| Written::default())
        }
        (Data::Masks(_), _) => Err(CliError::Usage(format!(
            "{}: a mask set is written as one multi-channel .exr (one channel per mask key); \
             use .exr, or evaluate a single mask output as PNG",
            path.display()
        ))),
        (d, f) => Err(CliError::Usage(format!(
            "this output ({}) cannot be written as {f:?}",
            data_kind(d)
        ))),
    }
}

/// Writes a field as a PNG or EXR raster: the encoding and the clip count are worked out in the
/// setup's pool, the file is written by an IO thread, and a clip warning goes to stderr.
/// Returns the clipped pixels, if any.
fn write_raster(
    f: &Field,
    fmt: OutFormat,
    path: &Path,
    world: &WorldInfo,
    norm: NormMode,
    setup: &Setup,
) -> Result<Option<Clipped>, CliError> {
    let (enc, clipped) = setup
        .pool
        .install(|| raster_encoding(f, fmt, world, norm).map(|e| (e, clipped_pixels(f, e))))?;
    export_file(setup, path, || encode_field(f, enc))?;
    if let Some(c) = &clipped {
        eprintln!("{}", clipped_warning(path, f.kind, norm, c));
    }
    Ok(clipped)
}

/// A short name of the kind of a value.
pub fn data_kind(d: &Data) -> &'static str {
    match d {
        Data::Field(_) => "field",
        Data::Paths(_) => "paths",
        Data::Points(_) => "points",
        Data::Masks(_) => "masks",
    }
}

/// Sun of the hillshade: azimuth 315 degrees (north-west), elevation 45 degrees. The light
/// vector in (east, north, up) is `(sin az cos el, cos az cos el, sin el)` =
/// `(-1/2, 1/2, 1/sqrt 2)`, written as exact constants so no libm call enters the result.
const SUN: [f64; 3] = [-0.5, 0.5, std::f64::consts::FRAC_1_SQRT_2];

/// Hillshade of channel 0 of a height field: 8-bit grey, rows north first (file order).
/// Lambert shading of the surface normal from central differences (one-sided at the borders,
/// clamped), sun from the north-west at 45 degrees; flat ground is `round(255 / sqrt 2)` = 180.
/// Only `+ - * / sqrt` in f64: the same bits on every machine.
///
/// `terrane_testkit::images::hillshade` is a separate Lambert shade for test images (settable
/// sun, std trig). They are not merged: this one must stay libm-free with its exact sun, and
/// merging would change the bits of the CLI hillshade PNG or of the testkit goldens.
pub fn hillshade(f: &Field) -> Vec<u8> {
    let (w, h) = (f.w() as i64, f.h() as i64);
    let px = f.region.px;
    let mut out = Vec::with_capacity((w * h).max(0) as usize);
    for fy in (0..h).rev() {
        for x in 0..w {
            let z = |dx: i64, dy: i64| f64::from(f.get_clamped(x + dx, fy + dy, 0));
            let (x0, x1) = ((x - 1).max(0), (x + 1).min(w - 1));
            let (y0, y1) = ((fy - 1).max(0), (fy + 1).min(h - 1));
            let dzdx = if x1 > x0 {
                (z(x1 - x, 0) - z(x0 - x, 0)) / ((x1 - x0) as f64 * px)
            } else {
                0.0
            };
            let dzdy = if y1 > y0 {
                (z(0, y1 - fy) - z(0, y0 - fy)) / ((y1 - y0) as f64 * px)
            } else {
                0.0
            };
            let n = [-dzdx, -dzdy, 1.0];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let d = (n[0] * SUN[0] + n[1] * SUN[1] + n[2] * SUN[2]) / len;
            let v = if d.is_finite() {
                d.clamp(0.0, 1.0)
            } else {
                0.0
            };
            out.push((v * 255.0).round() as u8);
        }
    }
    out
}

/// The hillshade as an 8-bit grey PNG.
pub fn hillshade_png(f: &Field) -> IoResult<Vec<u8>> {
    let mut buf = Vec::new();
    write_png_gray8(&mut buf, f.w(), f.h(), &hillshade(f))?;
    Ok(buf)
}

/// `<dir>/<stem>.hillshade.png` next to `out`.
pub fn default_hillshade_path(out: &Path) -> PathBuf {
    let stem = out
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out")
        .to_string();
    out.with_file_name(format!("{stem}.hillshade.png"))
}

fn run_eval(
    a: &EvalArgs,
    sel: &str,
    project: &Project,
    setup: &Setup,
    reg: &Arc<Registry>,
) -> Result<Value, CliError> {
    let (id, port_in_sel) = find_node(&project.graph, sel)?;
    let asked = a.port.as_deref().or(port_in_sel.as_deref());
    let port = pick_port(reg, &project.graph, id, asked)?;
    OutFormat::of(&a.out)?;
    let target = PortRef::new(id, &port);
    // the self-test's own GPU jobs are not this request's
    selftest_kernels(project, setup, target.node);
    let jobs_before = setup.gpu_jobs_run();
    let hits_before = setup.gpu_cache_hits();
    let data = evaluate(project, setup, &target, a.res)?;
    let written = write_data(&data, &a.out, &project.world, a.norm, setup)?;
    let mut summary = json!({
        "node": id.0,
        "port": port,
        "res": a.res,
        "kind": data_kind(&data),
        "out": a.out.display().to_string(),
        "threads": setup.threads,
        "backend": setup.backend_name(),
        // Jobs the GPU really ran for this request: "backend" names the active compute
        // backend, while a node without an attached kernel still runs on the CPU.
        "gpu_jobs": setup.gpu_jobs_run().saturating_sub(jobs_before),
        // Steps planned on the GPU that this request took from the cache: GPU work it used
        // without running a job (the self-test can make the request's steps; see
        // `selftest_kernels`).
        "gpu_cache_hits": setup.gpu_cache_hits().saturating_sub(hits_before),
    });
    if let Some(c) = &written.clipped {
        summary["clipped"] = c.to_json();
    }
    if let Data::Masks(_) = &data {
        add_mask_summary(&mut summary, &written);
    }
    if let Data::Field(f) = &data {
        add_field_summary(&mut summary, f);
        if f.kind == FieldKind::Height && !a.no_hillshade {
            summary["hillshade"] = json!(write_hillshade(a, setup, f)?.display().to_string());
        }
    }
    Ok(summary)
}

/// The size and the channels (name and value range) of a written mask set.
fn add_mask_summary(summary: &mut Value, written: &Written) {
    if let Some((w, h)) = written.size {
        summary["size"] = json!([w, h]);
    }
    summary["channels"] = written
        .channels
        .iter()
        .map(|(name, r)| match r {
            Some((lo, hi)) => json!({"name": name, "range": [lo, hi]}),
            None => json!({"name": name}),
        })
        .collect();
}

/// The size, kind and value range of a field.
fn add_field_summary(summary: &mut Value, f: &Field) {
    summary["size"] = json!([f.w(), f.h()]);
    summary["field_kind"] = json!(format!("{:?}", f.kind));
    if let Some((lo, hi)) = f.min_max(0) {
        summary["range"] = json!([lo, hi]);
    }
}

/// Writes the hillshade of a height field to `--hillshade` (default next to `--out`); returns
/// its path.
fn write_hillshade(a: &EvalArgs, setup: &Setup, f: &Field) -> Result<PathBuf, CliError> {
    let hp = a
        .hillshade
        .clone()
        .unwrap_or_else(|| default_hillshade_path(&a.out));
    export_file(setup, &hp, || hillshade_png(f))?;
    Ok(hp)
}

/// Parses `<node>:<action>`; the node part may itself be a label.
pub fn split_action(s: &str) -> Result<(&str, &str), CliError> {
    match s.rsplit_once(':') {
        Some((n, a)) if !n.is_empty() && !a.is_empty() => Ok((n, a)),
        _ => Err(CliError::Usage(format!(
            "--action `{s}`: use <node>:<action id>"
        ))),
    }
}

fn run_action(
    a: &EvalArgs,
    act: &str,
    project: &Project,
    setup: &Setup,
    reg: &Arc<Registry>,
) -> Result<Value, CliError> {
    let (node_sel, action_id) = split_action(act)?;
    let ResolvedAction {
        id,
        doc,
        node,
        action: aspec,
    } = resolve_action(project, reg, node_sel, action_id)?;
    let params = &project.graph.nodes[&id].params;
    let res = node.action_inputs_res(action_id, params).unwrap_or(a.res);
    let mut b = action_backend(project, setup, id, doc, node.spec(), aspec, res)?;
    std::fs::create_dir_all(&a.out)
        .map_err(|e| CliError::Failed(format!("{}: {e}", a.out.display())))?;
    // node code runs in the evaluation pool (plan 2.9), like every evaluation step
    let out_dir = a.out.clone();
    let result = setup
        .pool
        .install(|| b.run_action(node.as_ref(), action_id, ViewInfo::default(), Some(out_dir)))
        .map_err(|e| match e {
            terrane_core::error::NodeError::Cancelled => CliError::Cancelled,
            e => CliError::Failed(format!("node {} action `{action_id}`: {e}", id.0)),
        })?;
    let mut summary = json!({
        "node": id.0,
        "action": action_id,
        "res": res,
    });
    summary["result"] = describe_result(&result, &a.out, action_id, &project.world, a.norm, setup)?;
    Ok(summary)
}

/// A node of the project and one of its actions.
struct ResolvedAction<'p> {
    id: NodeId,
    doc: &'p NodeDoc,
    node: Arc<dyn Node>,
    action: &'static ActionSpec,
}

/// The node `node_sel`, its document, its implementation and its action `action_id`; usage
/// errors name what is missing.
fn resolve_action<'p>(
    project: &'p Project,
    reg: &Registry,
    node_sel: &str,
    action_id: &str,
) -> Result<ResolvedAction<'p>, CliError> {
    let (id, _) = find_node(&project.graph, node_sel)?;
    let doc = project
        .graph
        .nodes
        .get(&id)
        .ok_or_else(|| CliError::Usage(format!("no node with id {}", id.0)))?;
    let node = reg.get(&doc.type_id).ok_or_else(|| {
        CliError::Usage(format!(
            "node {} has the unknown type `{}`",
            id.0, doc.type_id
        ))
    })?;
    let spec = node.spec();
    let aspec = spec.action(action_id).ok_or_else(|| {
        CliError::Usage(format!(
            "node {} ({}) has no action `{action_id}`; actions: {}",
            id.0,
            spec.type_id,
            spec.actions
                .iter()
                .map(|x| x.id)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })?;
    Ok(ResolvedAction {
        id,
        doc,
        node: node.clone(),
        action: aspec,
    })
}

/// The backend an action runs on: the node's parameters, the world at `res`, its paint
/// resources and, when the action needs them, its evaluated inputs.
fn action_backend(
    project: &Project,
    setup: &Setup,
    id: NodeId,
    doc: &NodeDoc,
    spec: &'static NodeSpec,
    aspec: &ActionSpec,
    res: u32,
) -> Result<MemBackend, CliError> {
    let region = project.world.grid_region(res);
    let mut b = MemBackend::new(spec, region)
        .with_world(project.world.clone())
        .with_seed(project.world.seed)
        .with_quality(terrane_core::ctx::Quality::Final)
        .with_params(&doc.params)
        .map_err(|e| CliError::Failed(format!("node {}: {e}", id.0)))?
        .with_action_target(id, Arc::new(project.graph.clone()));
    let table = project.resource_table();
    for (_, v) in doc.params.iter() {
        if let ParamValue::Paint(Some(rid)) = v
            && let Some(r) = table.get(*rid)
        {
            b = b.resource(*rid, (*r).clone());
        }
    }
    if aspec.needs.inputs_res.is_some() {
        let snap = GraphSnapshot::new(project.graph.clone(), 0);
        for inp in spec.inputs {
            for (slot, src) in snap.input_slots(id, inp.id) {
                let d = evaluate(project, setup, src, res)?;
                b = b.input_at(inp.id, slot, d);
            }
        }
    }
    Ok(b)
}

/// The JSON form of an action result; `Image` and `Paths` results are written to `dir` as
/// `<action>.png` and `<action>.svg` (encoded in the setup's pool, written by an IO thread).
pub fn describe_result(
    r: &ActionResult,
    dir: &Path,
    action_id: &str,
    world: &WorldInfo,
    norm: NormMode,
    setup: &Setup,
) -> Result<Value, CliError> {
    let ser = |v: Result<Value, serde_json::Error>| v.map_err(|e| CliError::Failed(e.to_string()));
    Ok(match r {
        ActionResult::ParamEdits(edits) => {
            let list: Vec<Value> = edits
                .iter()
                .map(|e| {
                    Ok(json!({"param": e.param, "value": ser(serde_json::to_value(&e.value))?}))
                })
                .collect::<Result<_, CliError>>()?;
            json!({"kind": "ParamEdits", "edits": list})
        }
        ActionResult::GraphEdits(p) => {
            json!({"kind": "GraphEdits", "patch": ser(serde_json::to_value(p))?})
        }
        ActionResult::FileWritten(p) => {
            json!({"kind": "FileWritten", "path": p.display().to_string()})
        }
        ActionResult::Paths(p) => {
            let path = dir.join(format!("{action_id}.svg"));
            write_data(&Data::Paths(Arc::new(p.clone())), &path, world, norm, setup)?;
            json!({"kind": "Paths", "curves": p.paths.len(), "path": path.display().to_string()})
        }
        ActionResult::Palette(p) => {
            json!({"kind": "Palette", "palette": ser(serde_json::to_value(p))?})
        }
        ActionResult::ResourceEdit(id, _) => {
            json!({"kind": "ResourceEdit", "resource": ser(serde_json::to_value(id))?})
        }
        ActionResult::Image(f) => {
            let path = dir.join(format!("{action_id}.png"));
            let clipped = write_raster(f, OutFormat::Png, &path, world, norm, setup)?;
            let mut v = json!({"kind": "Image", "size": [f.w(), f.h()], "path": path.display().to_string()});
            if let Some(c) = &clipped {
                v["clipped"] = c.to_json();
            }
            v
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::region::Region;
    use terrane_testkit::golden::Golden;

    fn trial_registry() -> Arc<Registry> {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        Arc::new(r)
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    fn args(project: &str, node: Option<&str>, out: &Path, res: u32) -> EvalArgs {
        EvalArgs {
            project: fixture(project),
            node: node.map(str::to_string),
            port: None,
            res,
            out: out.to_path_buf(),
            action: None,
            hillshade: None,
            no_hillshade: false,
            norm: NormMode::World,
            flags: crate::EvalFlags::default(),
        }
    }

    fn landscape() -> Project {
        let st = Setup::cpu(&trial_registry(), 1).unwrap();
        load_project(&st, &fixture("trial-landscape.terrane")).unwrap()
    }

    #[test]
    fn a_project_finds_files_next_to_it_from_any_working_folder() {
        use terrane_core::params::ParamValue;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("p.files")).unwrap();
        std::fs::write(dir.path().join("p.files/h.png"), b"png").unwrap();
        let mut project = Project::new("p");
        let mut n = NodeDoc::new("import.import");
        n.params
            .set("file", ParamValue::FilePath("p.files/h.png".into()));
        let id = project.graph.add_node(n);
        let path = dir.path().join("p.terrane");
        project.save(&path).unwrap();
        let st = Setup::cpu(&trial_registry(), 1).unwrap();
        let want = dir.path().join("p.files/h.png");
        let want = Some(ParamValue::FilePath(want.to_string_lossy().into_owned()));
        let loaded = load_project(&st, &path).unwrap();
        assert_eq!(loaded.graph.nodes[&id].params.get("file").cloned(), want);
    }

    #[test]
    fn find_node_by_id_label_type_and_port() {
        let p = landscape();
        let g = &p.graph;
        assert_eq!(find_node(g, "5").unwrap(), (NodeId(5), None));
        assert_eq!(find_node(g, "Stack").unwrap(), (NodeId(5), None));
        assert_eq!(
            find_node(g, "Thermal:deposit").unwrap(),
            (NodeId(3), Some("deposit".into()))
        );
        assert_eq!(find_node(g, "trial.blur").unwrap(), (NodeId(1), None));
        assert!(find_node(g, "99").is_err());
        assert!(find_node(g, "Nothing").is_err());
        // a type id used twice is ambiguous
        let mut g2 = g.clone();
        g2.add_node(terrane_core::graph::NodeDoc::new("trial.blur"));
        assert!(
            matches!(find_node(&g2, "trial.blur"), Err(CliError::Usage(m)) if m.contains("2 nodes"))
        );
    }

    #[test]
    fn pick_port_default_and_checked() {
        let reg = trial_registry();
        let p = landscape();
        assert_eq!(
            pick_port(&reg, &p.graph, NodeId(3), None).unwrap(),
            "height"
        );
        assert_eq!(
            pick_port(&reg, &p.graph, NodeId(3), Some("deposit")).unwrap(),
            "deposit"
        );
        assert!(pick_port(&reg, &p.graph, NodeId(3), Some("nope")).is_err());
        assert!(pick_port(&Registry::new(), &p.graph, NodeId(3), None).is_err());
    }

    #[test]
    fn split_action_forms() {
        assert_eq!(split_action("8:measure").unwrap(), ("8", "measure"));
        assert_eq!(split_action("Actions:trace").unwrap(), ("Actions", "trace"));
        assert!(split_action("8").is_err());
        assert!(split_action(":x").is_err());
        assert!(split_action("8:").is_err());
    }

    #[test]
    fn out_format_by_extension() {
        assert_eq!(OutFormat::of(Path::new("a.PNG")).unwrap(), OutFormat::Png);
        assert_eq!(OutFormat::of(Path::new("a.exr")).unwrap(), OutFormat::Exr);
        assert_eq!(OutFormat::of(Path::new("a.svg")).unwrap(), OutFormat::Svg);
        assert_eq!(OutFormat::of(Path::new("a.csv")).unwrap(), OutFormat::Csv);
        assert_eq!(OutFormat::of(Path::new("a.ply")).unwrap(), OutFormat::Ply);
        assert!(OutFormat::of(Path::new("a.jpg")).is_err());
        assert!(OutFormat::of(Path::new("a")).is_err());
    }

    #[test]
    fn hillshade_of_flat_and_slopes() {
        let r = Region::on_grid(1.0, 0, 0, 4, 3);
        let flat = Field::filled(FieldKind::Height, r, 100.0);
        // n = (0, 0, 1): n . sun = 1/sqrt 2 -> round(180.31) = 180
        assert!(hillshade(&flat).iter().all(|&v| v == 180));
        // rising to the east by 1 m per m: n = (-1, 0, 1)/sqrt 2, n . sun = (0.5 + 0.7071)/sqrt 2
        let east = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32);
        let want = ((0.5 + std::f64::consts::FRAC_1_SQRT_2) / 2f64.sqrt() * 255.0).round() as u8;
        assert!(hillshade(&east).iter().all(|&v| v == want), "{want}");
        // rising to the north (facing the sun less): n = (0, -1, 1)/sqrt 2 -> (-0.5 + 0.7071)/sqrt 2
        let north = Field::from_fn(FieldKind::Height, r, |_, y, _| y as f32);
        let want = ((-0.5 + std::f64::consts::FRAC_1_SQRT_2) / 2f64.sqrt() * 255.0).round() as u8;
        assert!(hillshade(&north).iter().all(|&v| v == want));
        // a cliff facing away from the sun is black, never negative
        let steep = Field::from_fn(FieldKind::Height, r, |_, y, _| y as f32 * 1000.0);
        assert!(hillshade(&steep).iter().all(|&v| v == 0));
        // file order: the first row is north (highest y)
        let ramp = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, 1, 3),
            |_, y, _| [0.0, 0.0, 5.0][y as usize],
        );
        let hs = hillshade(&ramp);
        assert_eq!(hs.len(), 3);
        assert_ne!(hs[0], hs[2]);
        assert_eq!(hs[0], hs[1]); // rows 2 and 1 share the one-sided slope at the north border
        // NaN does not panic
        let nan = Field::filled(FieldKind::Height, r, f32::NAN);
        assert!(hillshade(&nan).iter().all(|&v| v == 0));
        assert!(hillshade_png(&flat).unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn hillshade_path_next_to_out() {
        assert_eq!(
            default_hillshade_path(Path::new("/tmp/x/height.png")),
            PathBuf::from("/tmp/x/height.hillshade.png")
        );
        assert_eq!(
            default_hillshade_path(Path::new("h.exr")),
            PathBuf::from("h.hillshade.png")
        );
    }

    #[test]
    fn encode_raster_by_kind() {
        let w = WorldInfo::default();
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let h = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32 * 100.0);
        for k in [FieldKind::Height, FieldKind::Mask, FieldKind::Scalar] {
            let f = Field::filled(k, r, 0.5);
            assert!(
                encode_raster(&f, OutFormat::Png, &w, NormMode::World)
                    .unwrap()
                    .starts_with(b"\x89PNG")
            );
        }
        let c = Field::new(FieldKind::Color, r);
        assert!(encode_raster(&c, OutFormat::Png, &w, NormMode::World).is_ok());
        let v = Field::new(FieldKind::Vector2, r);
        assert!(encode_raster(&v, OutFormat::Png, &w, NormMode::World).is_err());
        assert!(encode_raster(&v, OutFormat::Exr, &w, NormMode::World).is_ok());
        assert!(encode_raster(&h, OutFormat::Svg, &w, NormMode::World).is_err());
        // the world range and the measured range give different files
        assert_ne!(
            encode_raster(&h, OutFormat::Png, &w, NormMode::World).unwrap(),
            encode_raster(&h, OutFormat::Png, &w, NormMode::Measured).unwrap()
        );
    }

    /// Reads every channel of an EXR: (name, values north first), in file order.
    fn exr_channels(bytes: &[u8]) -> (usize, usize, Vec<(String, Vec<f32>)>) {
        use exr::prelude::*;
        let img = read()
            .no_deep_data()
            .largest_resolution_level()
            .all_channels()
            .first_valid_layer()
            .all_attributes()
            .non_parallel()
            .from_buffered(std::io::Cursor::new(bytes))
            .unwrap();
        let l = &img.layer_data;
        let chans = l
            .channel_data
            .list
            .iter()
            .map(|c| {
                (
                    c.name.to_string(),
                    c.sample_data.values_as_f32().collect::<Vec<f32>>(),
                )
            })
            .collect();
        (l.size.width(), l.size.height(), chans)
    }

    #[test]
    fn clipped_pixels_counts_values_outside_the_png_range() {
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let vals = [-5.0, 0.0, 50.0, 100.0, 100.5, f32::NAN, 1e9, f32::INFINITY];
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| vals[(y * 4 + x) as usize]);
        let png = FieldEncoding::Png16 {
            norm: Norm::new(0.0, 100.0),
        };
        let c = clipped_pixels(&h, png).unwrap();
        // -5, 100.5, 1e9 and +inf; NaN is written as 0, not clipped
        assert_eq!((c.count, c.total), (4, 8));
        assert_eq!((c.lo, c.hi, c.min, c.max), (0.0, 100.0, -5.0, 1e9));
        // nothing clipped, or an encoding that keeps the values: no report
        assert!(
            clipped_pixels(
                &h,
                FieldEncoding::Png16 {
                    norm: Norm::new(-10.0, f32::INFINITY)
                }
            )
            .is_none()
        );
        let exr = FieldEncoding::Exr {
            precision: ExrPrecision::F32,
        };
        assert!(clipped_pixels(&h, exr).is_none());
        // measured norm never clips finite values
        let finite = Field::from_fn(FieldKind::Height, r, |x, y, _| (x * 7 + y) as f32 - 3.0);
        let w = WorldInfo::default();
        let enc = raster_encoding(&finite, OutFormat::Png, &w, NormMode::Measured).unwrap();
        assert!(clipped_pixels(&finite, enc).is_none());
        // the warning names the file, the count and the way out
        let msg = clipped_warning(Path::new("h.png"), FieldKind::Height, NormMode::World, &c);
        assert!(
            msg.contains("h.png") && msg.contains("4 of 8 pixels"),
            "{msg}"
        );
        assert!(msg.contains("--norm measured"), "{msg}");
        let msg = clipped_warning(Path::new("m.png"), FieldKind::Mask, NormMode::World, &c);
        assert!(!msg.contains("--norm"), "{msg}");
    }

    #[test]
    fn maskset_exr_has_one_named_channel_per_key() {
        let r = Region::on_grid(2.0, 3, 5, 6, 4);
        let mut m = MaskSet::default();
        assert!(encode_maskset_exr(&m).is_err()); // empty
        let snow = Field::from_fn(FieldKind::Mask, r, |x, y, _| (x + 10 * y) as f32 / 100.0);
        m.insert("snow", Arc::new(snow.clone())).unwrap();
        m.insert(
            "water_depth",
            Arc::new(Field::filled(FieldKind::Scalar, r, 2.5)),
        )
        .unwrap();
        m.insert(
            "user.species.pine",
            Arc::new(Field::filled(FieldKind::Mask, r, 0.75)),
        )
        .unwrap();
        let bytes = encode_maskset_exr(&m).unwrap();
        let (w, h, chans) = exr_channels(&bytes);
        assert_eq!((w, h), (6, 4));
        let names: Vec<&str> = chans.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["snow", "user.species.pine", "water_depth"]);
        // values as stored (f32), north first
        assert_eq!(chans[0].1, f32_from_field(&snow, 0).unwrap());
        assert!(chans[1].1.iter().all(|&v| v == 0.75));
        assert!(chans[2].1.iter().all(|&v| v == 2.5));
        // maps on different regions cannot share one file
        let mut bad = m.clone();
        bad.insert(
            "sand",
            Arc::new(Field::new(
                FieldKind::Mask,
                Region::on_grid(2.0, 0, 0, 6, 4),
            )),
        )
        .unwrap();
        assert!(encode_maskset_exr(&bad).is_err());
        // a field of several channels: OpenEXR sorts `user.a.R`, `.G`, `.B`, `.A` by name, and
        // the channel list is in the file's order
        let mut v = MaskSet::default();
        v.insert("user.a", Arc::new(Field::filled(FieldKind::Color, r, 1.0)))
            .unwrap();
        v.insert("user.a.b", Arc::new(Field::filled(FieldKind::Mask, r, 0.5)))
            .unwrap();
        let listed: Vec<String> = maskset_channels(&v)
            .unwrap()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let (_, _, chans) = exr_channels(&encode_maskset_exr(&v).unwrap());
        let in_file: Vec<String> = chans.into_iter().map(|(n, _)| n).collect();
        assert_eq!(
            listed,
            ["user.a.A", "user.a.B", "user.a.G", "user.a.R", "user.a.b"]
        );
        assert_eq!(listed, in_file);
    }

    #[test]
    fn eval_writes_a_mask_set_as_one_exr() {
        let reg = trial_registry();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("masks.exr");
        let s = run(
            &args("trial-landscape.terrane", Some("Masks"), &out, 64),
            &Setup::cpu(&reg, 1).unwrap(),
            &reg,
        )
        .unwrap();
        assert_eq!(s["kind"], "masks");
        assert_eq!(s["size"], json!([64, 64]));
        assert_eq!(s["channels"][0]["name"], "user.lowland");
        let (w, h, chans) = exr_channels(&std::fs::read(&out).unwrap());
        assert_eq!((w, h, chans.len()), (64, 64, 1));
        assert_eq!(chans[0].0, "user.lowland");
        // a mask set as PNG is a usage error that names .exr
        let png = dir.path().join("masks.png");
        let e = run(
            &args("trial-landscape.terrane", Some("Masks"), &png, 64),
            &Setup::cpu(&reg, 1).unwrap(),
            &reg,
        )
        .unwrap_err();
        assert!(
            matches!(&e, CliError::Usage(m) if m.contains(".exr")),
            "{e:?}"
        );
    }

    #[test]
    fn write_data_checks_kind_and_format() {
        let st = Setup::cpu(&trial_registry(), 1).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let w = WorldInfo::default();
        let f = Data::Field(Arc::new(Field::new(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, 4, 4),
        )));
        assert!(write_data(&f, &dir.path().join("a.png"), &w, NormMode::World, &st).is_ok());
        assert!(write_data(&f, &dir.path().join("a.csv"), &w, NormMode::World, &st).is_err());
        let p = Data::Paths(Arc::new(terrane_core::paths::PathSet::default()));
        assert!(write_data(&p, &dir.path().join("a.svg"), &w, NormMode::World, &st).is_ok());
        assert!(write_data(&p, &dir.path().join("a.png"), &w, NormMode::World, &st).is_err());
        let pts = Data::Points(Arc::new(terrane_core::points::PointSet::default()));
        assert!(write_data(&pts, &dir.path().join("a.csv"), &w, NormMode::World, &st).is_ok());
        assert!(write_data(&pts, &dir.path().join("a.ply"), &w, NormMode::World, &st).is_ok());
        assert_eq!(data_kind(&pts), "points");
    }

    /// Definition of done: `terrane eval` on a fixture writes the expected PNG (golden), and
    /// the hillshade too. `TERRANE_BLESS=1` rewrites `tests/golden/`.
    #[test]
    fn eval_fixture_matches_golden() {
        let reg = trial_registry();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("stack.png");
        let a = args("trial-landscape.terrane", Some("Stack"), &out, 256);
        let s = run(&a, &Setup::cpu(&reg, 2).unwrap(), &reg).unwrap();
        assert_eq!(s["node"], 5);
        assert_eq!(s["port"], "height");
        assert_eq!(s["size"], json!([256, 256]));
        let png = std::fs::read(&out).unwrap();
        let hs = std::fs::read(dir.path().join("stack.hillshade.png")).unwrap();
        let g = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
        g.check_bytes("eval-landscape-stack-256.png", &png).unwrap();
        g.check_bytes("eval-landscape-stack-256.hillshade.png", &hs)
            .unwrap();
    }

    /// Low free memory changes the time of `terrane eval`, not its result.
    #[test]
    fn a_low_and_a_high_cap_give_the_same_bits() {
        let reg = trial_registry();
        let p = landscape();
        let target = PortRef::new(NodeId(5), "height");
        let run = |cap: u64| {
            let mut st = Setup::cpu(&reg, 4).unwrap();
            // the cap of the test, not of this computer
            st.memory = None;
            st.exec.engine().budget().set_cap(cap);
            evaluate(&p, &st, &target, 512).unwrap()
        };
        let (low, high) = (run(1 << 20), run(u64::MAX));
        assert!(low.as_field().unwrap().bits_eq(high.as_field().unwrap()));
    }

    /// Definition of done: the same PNG for 1 and 4 threads on the CPU, for every field output
    /// of the landscape fixture.
    #[test]
    fn same_png_for_one_and_four_threads() {
        let reg = trial_registry();
        let st = Setup::cpu(&reg, 1).unwrap();
        let p = landscape();
        let dir = tempfile::tempdir().unwrap();
        let mut checked = 0;
        for (id, n) in &p.graph.nodes {
            let Some(spec) = reg.spec(&n.type_id) else {
                continue;
            };
            for o in spec.outputs {
                let target = PortRef::new(*id, o.id);
                let a = evaluate(&p, &Setup::cpu(&reg, 1).unwrap(), &target, 192).unwrap();
                // M0 threads verifier: every output (paths and points too) at 7 threads, more
                // threads than cores (plan 2.9). 2 and 3 threads: crates/packs/terrane-pack-trial/
                // tests/threads.rs.
                let c = evaluate(&p, &Setup::cpu(&reg, 7).unwrap(), &target, 192).unwrap();
                let same = match (&a, &c) {
                    (Data::Field(x), Data::Field(y)) => x.bits_eq(y),
                    _ => format!("{a:?}") == format!("{c:?}"),
                };
                assert!(same, "{} {} at 7 threads", n.type_id, o.id);
                let b = evaluate(&p, &Setup::cpu(&reg, 4).unwrap(), &target, 192).unwrap();
                if let (Data::Field(fa), Data::Field(fb)) = (&a, &b) {
                    assert!(fa.bits_eq(fb), "{} {}", n.type_id, o.id);
                    if fa.kind != FieldKind::Vector2 {
                        let pa = dir.path().join("a.png");
                        let pb = dir.path().join("b.png");
                        write_data(&a, &pa, &p.world, NormMode::World, &st).unwrap();
                        write_data(&b, &pb, &p.world, NormMode::World, &st).unwrap();
                        assert_eq!(std::fs::read(&pa).unwrap(), std::fs::read(&pb).unwrap());
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked >= 8, "{checked}");
    }

    #[test]
    fn eval_paths_points_and_errors() {
        let reg = trial_registry();
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("path.svg");
        let s = run(
            &args("trial-landscape.terrane", Some("Path"), &svg, 128),
            &Setup::cpu(&reg, 1).unwrap(),
            &reg,
        )
        .unwrap();
        assert_eq!(s["kind"], "paths");
        assert!(std::fs::read_to_string(&svg).unwrap().contains("<svg"));
        let csv = dir.path().join("pts.csv");
        let s = run(
            &args("trial-landscape.terrane", Some("Points:points"), &csv, 128),
            &Setup::cpu(&reg, 1).unwrap(),
            &reg,
        )
        .unwrap();
        assert_eq!(s["kind"], "points");
        // a mask output, no hillshade
        let m = dir.path().join("density.png");
        let s = run(
            &args("trial-landscape.terrane", Some("Points:density"), &m, 128),
            &Setup::cpu(&reg, 1).unwrap(),
            &reg,
        )
        .unwrap();
        assert!(s.get("hillshade").is_none());
        // missing file, unknown node, empty registry
        let bad = args("missing.terrane", Some("1"), &m, 128);
        assert!(matches!(
            run(&bad, &Setup::cpu(&reg, 1).unwrap(), &reg),
            Err(CliError::Usage(_))
        ));
        let bad = args("trial-landscape.terrane", Some("Nope"), &m, 128);
        assert!(matches!(
            run(&bad, &Setup::cpu(&reg, 1).unwrap(), &reg),
            Err(CliError::Usage(_))
        ));
        let bad = args("trial-landscape.terrane", Some("Stack"), &m, 128);
        assert!(
            run(
                &bad,
                &Setup::cpu(&reg, 1).unwrap(),
                &Arc::new(Registry::new())
            )
            .is_err()
        );
        // an unconnected required input fails with exit code 1, no panic
        let bad = args("trial-params.terrane", Some("trial.convert_color"), &m, 128);
        let e = run(&bad, &Setup::cpu(&reg, 1).unwrap(), &reg).unwrap_err();
        assert_eq!(e.exit_code(), crate::EXIT_ERROR);
    }

    #[test]
    fn eval_runs_node_actions() {
        let reg = trial_registry();
        let dir = tempfile::tempdir().unwrap();
        let mut a = args("trial-landscape.terrane", None, dir.path(), 128);
        let mut kinds = Vec::new();
        for act in [
            "measure",
            "add_source",
            "export_stats",
            "trace",
            "palette",
            "stamp",
            "shade",
        ] {
            a.action = Some(format!("Actions:{act}"));
            let s = run(&a, &Setup::cpu(&reg, 2).unwrap(), &reg)
                .unwrap_or_else(|e| panic!("{act}: {e}"));
            assert_eq!(s["action"], act);
            kinds.push(s["result"]["kind"].as_str().unwrap_or("").to_string());
        }
        assert_eq!(
            kinds,
            [
                "ParamEdits",
                "GraphEdits",
                "FileWritten",
                "Paths",
                "Palette",
                "ResourceEdit",
                "Image"
            ]
        );
        assert!(dir.path().join("trace.svg").exists());
        assert!(dir.path().join("shade.png").exists());
        a.action = Some("Actions:nope".into());
        assert!(matches!(
            run(&a, &Setup::cpu(&reg, 1).unwrap(), &reg),
            Err(CliError::Usage(_))
        ));
        a.action = Some("Actions".into());
        assert!(run(&a, &Setup::cpu(&reg, 1).unwrap(), &reg).is_err());
    }

    #[test]
    fn eval_error_maps_cancel() {
        assert!(matches!(
            eval_error(EvalError::Cancelled),
            CliError::Cancelled
        ));
        assert!(matches!(eval_error(EvalError::Cycle), CliError::Failed(_)));
    }

    #[test]
    fn selftest_needs_a_gpu_setup() {
        let reg = trial_registry();
        let p = landscape();
        let (stack, _) = find_node(&p.graph, "Stack").unwrap();
        assert!(selftest_kernels(&p, &Setup::cpu(&reg, 1).unwrap(), stack).is_empty());
    }

    #[test]
    fn eval_opts_take_setup_and_world() {
        let reg = trial_registry();
        let p = landscape();
        let o = eval_opts(&p, &Setup::cpu(&reg, 3).unwrap());
        assert_eq!(o.threads, Some(3));
        assert!(o.compute.is_none());
        assert!(!o.is_preview());
        assert_eq!(o.world, p.world);
    }

    /// Definition of done: `--compute gpu --gpu-allow-software` in strict mode gives a PNG
    /// within the kernel tolerance of the CPU one. The trial kernels (`trial.noise`,
    /// `trial.blur`) really run on the GPU (lavapipe here). Without a Vulkan adapter this fails,
    /// unless `TERRANE_GPU_TESTS=skip` (GP1c rule).
    #[cfg(feature = "gpu")]
    #[test]
    fn gpu_software_strict_png_within_tolerance() {
        use terrane_core::gpu::types::{ComputePolicy, GpuTol};
        use terrane_core::io::image_in::decode_png;
        let reg = trial_registry();
        let flags = crate::EvalFlags {
            threads: Some(terrane_core::eval::threads::ThreadSetting::Count(2)),
            compute: Some(ComputePolicy::GpuPreferred),
            gpu_allow_software: true,
            ..crate::EvalFlags::default()
        };
        let mut setup = Setup::from_flags(&flags, &reg).unwrap();
        let Some(gs) = setup.compute.take() else {
            let skip = std::env::var("TERRANE_GPU_TESTS").is_ok_and(|v| v.trim() == "skip");
            assert!(
                skip,
                "no Vulkan adapter ({:?}); set TERRANE_GPU_TESTS=skip to skip GPU tests",
                setup.notes
            );
            eprintln!("skipped (TERRANE_GPU_TESTS=skip): no Vulkan adapter");
            return;
        };
        let kernels = gs.kernels.clone();
        assert!(kernels.lookup("trial.noise").is_some(), "{:?}", setup.notes);
        assert!(kernels.lookup("trial.blur").is_some(), "{:?}", setup.notes);
        setup.compute = Some(gs.with_strict(true));
        assert!(setup.backend_name().starts_with("gpu/"));
        // the PNG tolerance: the kernel's, plus one 16-bit quantisation step
        /// One step of a 16-bit PNG over the normalised range 0..1.
        const PNG16_STEP: f32 = 1.0 / 65535.0;
        let png_tol = GpuTol {
            max_abs: GpuTol::SMOOTH.max_abs + PNG16_STEP,
            rms: GpuTol::SMOOTH.rms + PNG16_STEP,
            outlier_fraction: 0.0,
        };
        let p = landscape();
        // the interim self-test passes both trial kernels on this adapter, once per setup
        let (stack, _) = find_node(&p.graph, "Stack").unwrap();
        let st = selftest_kernels(&p, &setup, stack);
        for t in ["trial.noise", "trial.blur"] {
            assert!(
                st.iter()
                    .any(|(k, o)| k == t && *o == SelftestOutcome::Passed),
                "{t}: {st:?}"
            );
        }
        assert!(selftest_kernels(&p, &setup, stack).is_empty());
        // A request at the self-test size takes its GPU steps from the self-test's cache
        // entries: it runs no GPU job, and the GPU work it used is counted as cache hits.
        let (noise, _) = find_node(&p.graph, "Noise").unwrap();
        let (jobs_before, hits_before) = (setup.gpu_jobs_run(), setup.gpu_cache_hits());
        evaluate(&p, &setup, &PortRef::new(noise, "height"), SELFTEST_RES).unwrap();
        assert_eq!(
            setup.gpu_jobs_run(),
            jobs_before,
            "the cache entries were not used"
        );
        assert!(
            setup.gpu_cache_hits() > hits_before,
            "the GPU work taken from the cache was not counted"
        );
        // Noise and Blur have kernels; Stack has none (its inputs may run on the GPU)
        for (sel, has_kernel) in [("Noise", true), ("Blur", true), ("Stack", false)] {
            let (id, _) = find_node(&p.graph, sel).unwrap();
            let t = PortRef::new(id, "height");
            let jobs_before = setup.gpu_jobs_run();
            let g = evaluate(&p, &setup, &t, 256).unwrap();
            let jobs = setup.gpu_jobs_run() - jobs_before;
            if has_kernel {
                assert!(jobs > 0, "{sel}: no GPU job ran ({:?})", setup.notes);
            }
            let c = evaluate(&p, &Setup::cpu(&reg, 2).unwrap(), &t, 256).unwrap();
            let (Data::Field(g), Data::Field(c)) = (&g, &c) else {
                panic!("not fields")
            };
            let rep = GpuTol::SMOOTH.compare(c.data(), g.data(), p.world.height_span());
            assert!(rep.pass, "{sel}: {rep:?}");
            let pg = encode_raster(g, OutFormat::Png, &p.world, NormMode::World).unwrap();
            let pc = encode_raster(c, OutFormat::Png, &p.world, NormMode::World).unwrap();
            let (dg, dc) = (decode_png(&pg).unwrap(), decode_png(&pc).unwrap());
            assert_eq!((dg.w, dg.h, dg.channels), (dc.w, dc.h, dc.channels));
            let rep = png_tol.compare(&dc.data, &dg.data, 1.0);
            assert!(rep.pass, "{sel} PNG: {rep:?}");
            eprintln!("{sel}: {jobs} GPU jobs, PNG max diff {}", rep.max_abs);
        }
    }

    /// Plan 2.9 / 2.10: the CPU parts of a GPU kernel (`gx.cpu`) run in the process's
    /// evaluation pool (`terrane-eval-N`), not on the GPU lane, and every evaluation of a setup
    /// uses its one pool and executor. A probe kernel for `trial.noise` records the thread of
    /// its `gx.cpu` call, then runs the real trial kernel. Strict, on lavapipe; without a
    /// Vulkan adapter it fails unless `TERRANE_GPU_TESTS=skip`.
    #[cfg(feature = "gpu")]
    #[test]
    fn gpu_kernel_cpu_parts_run_in_the_eval_pool() {
        use std::sync::Mutex;
        use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
        use terrane_core::gpu::registry::GpuRegistry;
        use terrane_core::gpu::types::{
            ComputePolicy, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuSetup,
        };
        use terrane_core::params::Params;
        use terrane_pack_trial::gpu::NOISE_KERNEL;

        static SEEN: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
        struct Probe;
        impl GpuKernel for Probe {
            fn spec(&self) -> &'static GpuKernelSpec {
                NOISE_KERNEL.spec()
            }
            fn supports(&self, p: &Params, q: Quality, l: LevelInfo, c: &GpuCaps) -> bool {
                NOISE_KERNEL.supports(p, q, l, c)
            }
            fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
                gx.cpu(&mut || {
                    let name = std::thread::current().name().map(str::to_string);
                    SEEN.lock().unwrap_or_else(|p| p.into_inner()).push(name);
                });
                NOISE_KERNEL.eval(ctx, gx)
            }
        }
        static PROBE: Probe = Probe;

        let reg = trial_registry();
        let flags = crate::EvalFlags {
            threads: Some(terrane_core::eval::threads::ThreadSetting::Count(2)),
            compute: Some(ComputePolicy::GpuPreferred),
            gpu_allow_software: true,
            ..crate::EvalFlags::default()
        };
        let mut setup = Setup::from_flags(&flags, &reg).unwrap();
        let Some(gs) = setup.compute.take() else {
            let skip = std::env::var("TERRANE_GPU_TESTS").is_ok_and(|v| v.trim() == "skip");
            assert!(skip, "no Vulkan adapter ({:?})", setup.notes);
            eprintln!("skipped (TERRANE_GPU_TESTS=skip): no Vulkan adapter");
            return;
        };
        let mut kernels = GpuRegistry::for_nodes(&reg);
        kernels.attach(&PROBE);
        assert!(kernels.problems().is_empty(), "{:?}", kernels.problems());
        setup.compute = Some(
            GpuSetup::new(
                gs.executor.clone(),
                Arc::new(kernels),
                ComputePolicy::GpuPreferred,
                gs.cost.clone(),
            )
            .with_strict(true),
        );
        // the engine of the setup uses the setup's pool for T threads
        assert!(Arc::ptr_eq(
            &setup.exec.engine().pool_for(setup.threads).unwrap(),
            &setup.pool
        ));
        let p = landscape();
        let (noise, _) = find_node(&p.graph, "Noise").unwrap();
        let t = PortRef::new(noise, "height");
        // two evaluations (the first one also self-tests the probe kernel) on the one executor
        let before = setup.gpu_jobs_run();
        evaluate(&p, &setup, &t, 256).unwrap();
        evaluate(&p, &setup, &t, 320).unwrap();
        assert!(setup.gpu_jobs_run() > before, "no GPU job ran");
        let seen = SEEN.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert!(!seen.is_empty(), "the probe kernel never ran");
        for n in &seen {
            assert!(
                n.as_deref().is_some_and(|n| n.starts_with("terrane-eval-")),
                "gx.cpu ran on {n:?}, not in the evaluation pool"
            );
        }
    }
}
