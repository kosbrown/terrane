//! `terrane build` (plan 5 "CLI", 2.5 "Build driver", 2.9, 2.10 "Builds"). Owner: B4.
//!
//! `terrane build <project> [--profile NAME | --profile-json FILE] [--res N] [--tile N]
//! [--context-res N] [--mem-budget SIZE] [--out DIR] [--resume] [--force] [--progress json]
//! [--low-priority] [--accept-driver-change] [--threads ..] [--compute ..] [--gpu-adapter ..]
//! [--gpu-mem ..] [--gpu-allow-software]`
//!
//! The command resolves a build profile ([`resolve_profile`]: a JSON file, a profile saved in
//! the project under the setting [`profile::PROFILES_SETTING`], or a built-in profile;
//! [`DEFAULT_PROFILE`] when none is named), applies the command-line overrides, opens the
//! process's one evaluation setup with the profile's threads and compute policy (flags win over
//! the profile), plans the build (`terrane_core::build::plan`) and runs the driver
//! (`terrane_core::build::driver`). [`prepare`] is shared with `terrane plan`, so both print and
//! build the same plan.
//!
//! Seed variants (`--variants N [--vary NODE,...]`, HL15) are built by `cmd::variants`, which
//! re-plans the prepared build for each variant ([`replan`]) and runs it with [`run_one`].
//!
//! Progress: with `--progress json` every driver event is one JSON object per line on stdout
//! ([`event_json`]: `start`, `phase`, `work`, `tile`, `notice`, then `done` or `error`); without it a
//! percentage line goes to stderr and the summary JSON to stdout. Log lines (threads, backend)
//! always go to stderr.
//!
//! Cancel: SIGINT and SIGTERM set the build's cancel flag (no handler thread: the signal sets
//! the token's `AtomicBool` directly). The driver stops between requests and inside nodes and
//! leaves a resumable journal. Exit codes (plan 5): 0 done, 1 error (also a GPU stop), 2
//! cancelled, 3 preflight refused (not enough disk or memory; `--force` builds anyway). A build
//! that the memory cannot hold names the largest sizes that fit ([`memory_json`]).
//!
//! Compute: a profile with "Auto after benchmark" uses the GPU only when a `terrane gpu bench`
//! report is stored for the adapter; otherwise the build runs on the CPU with one log line.
//! Without a usable adapter `--compute gpu` also runs on the CPU with one log line (exit 0).

use crate::cmd::variants::{VariantArgs, build_variants};
use crate::{CliError, EvalFlags, Setup, emit, parse_size, registry};
use clap::Args;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use terrane_core::build::driver::{
    BuildError, BuildEvent, BuildOptions, BuildOutcome, BuildReport, EventSink, TileState,
    run_build,
};
use terrane_core::build::estimate::{Preflight, memory_check, preflight};
use terrane_core::build::export::OUTPUT_TAG;
use terrane_core::build::plan::{BuildInput, BuildPlan, smaller_builds};
use terrane_core::build::profile::{self, BuildProfile, ProfileCompute};
use terrane_core::eval::budget::default_limit;
use terrane_core::eval::memory::{Memory, gib};
use terrane_core::eval::progress::NodeRun;
use terrane_core::eval::request::CancelToken;
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::gpu::types::ComputePolicy;
use terrane_core::graph::{GraphSnapshot, NodeId};
use terrane_core::image_size::stored_width;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// The profile of a build when none is named.
pub const DEFAULT_PROFILE: &str = "Draft 1K";
/// The `--progress` value for JSON lines.
pub const PROGRESS_JSON: &str = "json";
/// Text progress prints a line each time the percentage passes a multiple of this.
pub const TEXT_PROGRESS_STEP_PERCENT: u64 = 10;

/// Profile choice and overrides, shared by `terrane build` and `terrane plan`.
#[derive(Args, Debug, Clone, Default, PartialEq)]
pub struct ProfileArgs {
    /// A profile saved in the project or a built-in one ("Draft 1K", "Preview 4K", "Final 8K",
    /// "Large 16K", "Huge 64K", "World 256K", "Region x4"). Default: Draft 1K at the image size
    /// of the project.
    #[arg(long, value_name = "NAME", conflicts_with = "profile_json")]
    pub profile: Option<String>,
    /// A profile as a JSON file (fields of the build profile; missing fields take defaults).
    #[arg(long, value_name = "FILE")]
    pub profile_json: Option<PathBuf>,
    /// Override the image width of the project or the profile (pixels across the world width).
    #[arg(long, value_name = "PX")]
    pub res: Option<u32>,
    /// Override the tile edge of the sweep in pixels.
    #[arg(long, value_name = "PX")]
    pub tile: Option<u32>,
    /// Override the context (simulation) resolution in pixels.
    #[arg(long, value_name = "PX")]
    pub context_res: Option<u32>,
    /// Memory budget of the build, for example `4G`. Default: the profile's, else half the RAM.
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    pub mem_budget: Option<u64>,
    /// Output folder. Default: the profile's folder template next to the project.
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
}

/// `terrane build`.
#[derive(Args, Debug)]
#[command(
    about = "Build a project's Output nodes to files (tiled, resumable).",
    long_about = "Build a project's Output nodes to files.\n\nTiled above the tile size, with a \
    journal so that --resume continues after a cancel (Ctrl-C) or a crash. Progress goes to \
    stderr, or as JSON lines to stdout with --progress json. The summary is JSON on stdout.\n\n\
    Exit codes: 0 done, 1 error, 2 cancelled, 3 preflight refused (not enough disk or memory; use \
    --force)."
)]
pub struct BuildArgs {
    /// The project file (`.terrane`).
    pub project: PathBuf,
    #[command(flatten)]
    pub profile: ProfileArgs,
    /// Continue from the journal of an earlier run in the same output folder.
    #[arg(long)]
    pub resume: bool,
    /// Build even when the check of the free disk and memory refuses.
    #[arg(long)]
    pub force: bool,
    /// Progress format: `json` prints one JSON object per event on stdout.
    #[arg(long, value_name = "json", value_parser = [PROGRESS_JSON])]
    pub progress: Option<String>,
    /// Nice +10 and the idle IO class.
    #[arg(long)]
    pub low_priority: bool,
    /// Resume on another adapter or driver: run the self-test again and continue.
    #[arg(long)]
    pub accept_driver_change: bool,
    #[command(flatten)]
    pub variants: VariantArgs,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// Everything a build or a plan needs, resolved from the command line.
pub struct Prepared {
    pub project: Project,
    pub profile: BuildProfile,
    pub setup: Setup,
    pub graph: GraphSnapshot,
    pub plan: BuildPlan,
    pub out_dir: PathBuf,
}

/// Runs `terrane build`.
pub fn main(a: &BuildArgs) -> Result<(), CliError> {
    let json = a.progress.as_deref() == Some(PROGRESS_JSON);
    let result = build(a, json);
    if json && let Err(e) = &result {
        // the child runner of the build tab reads the reason from the last line
        print_line(
            &json!({"event": "error", "message": e.to_string(), "exit_code": e.exit_code()}),
        );
    }
    result
}

fn build(a: &BuildArgs, json: bool) -> Result<(), CliError> {
    let cancel = CancelToken::new();
    cancel_on_signals(&cancel)?;
    let sink = if json { json_sink() } else { text_sink() };
    sink(&BuildEvent::Phase("load"));
    let p = prepare(&a.project, &a.profile, &a.flags, a.low_priority)?;
    for n in &p.setup.notes {
        eprintln!("terrane: {n}");
    }
    if cancel.is_cancelled() {
        return Err(CliError::Cancelled);
    }
    // Too little disk space is refused by the driver; a smaller size for the memory does not help.
    let disk = preflight(&p.plan.estimate, &p.out_dir, a.force);
    if !a.force && matches!(disk, Preflight::Ok { .. }) {
        let memory = memory_json(&p);
        if memory["refused"] == true {
            if json {
                print_line(&json!({"event": "memory", "memory": memory}));
            }
            return Err(CliError::Refused(memory_text(&memory)));
        }
    }
    if let Some(count) = a.variants.variants {
        let mut p = p;
        return build_variants(&mut p, a, count, &sink, json, &cancel);
    }
    let report = run_one(&p, a, &sink, json, &cancel)?;
    let summary = summary_json(&p, &report);
    if json {
        let mut done = summary.clone();
        done["event"] = json!("done");
        print_line(&done);
    } else {
        emit(&format!("{summary}\n"))?;
    }
    outcome_result(&report.outcome)
}

/// Runs one planned build: the plan phase, the `start` line and the plan notices, then the
/// driver into `p.out_dir`.
pub fn run_one(
    p: &Prepared,
    a: &BuildArgs,
    sink: &EventSink,
    json: bool,
    cancel: &CancelToken,
) -> Result<BuildReport, CliError> {
    sink(&BuildEvent::Phase("plan"));
    if json {
        print_line(&start_json(p));
    }
    for n in &p.plan.notices {
        sink(&BuildEvent::Notice(n.clone()));
    }
    let opts = BuildOptions {
        out_dir: p.out_dir.clone(),
        resume: a.resume,
        force: a.force,
        accept_driver_change: a.accept_driver_change,
        keep_scratch: false,
        on_event: Some(sink.clone()),
        memory: None,
    };
    run_build(&p.setup.exec, &p.graph, &p.plan, &opts, cancel).map_err(build_error)
}

/// Loads the project, resolves the profile and the setup, and plans the build.
pub fn prepare(
    project_path: &Path,
    pargs: &ProfileArgs,
    flags: &EvalFlags,
    low_priority: bool,
) -> Result<Prepared, CliError> {
    let mut project = load_project(project_path)?;
    crate::cmd::eval::resolve_files_next_to(&mut project, project_path);
    let mut profile = resolve_profile(&project, pargs)?;
    profile.low_priority |= low_priority;
    let reg = registry();
    let mut setup = Setup::from_flags(&effective_flags(flags, &profile), &reg)?;
    apply_bench_rule(&mut setup, flags, &profile);
    setup
        .exec
        .engine()
        .budget()
        .set_limit(build_budget(&profile));
    if setup.compute.is_some() {
        for node in output_nodes(&project, &reg, &profile) {
            crate::cmd::eval::selftest_kernels(&project, &setup, node);
        }
    }
    let (graph, plan) = plan_project(&project, &profile, &setup, project_path)?;
    let out_dir = out_dir(project_path, &profile, pargs.out.as_deref());
    Ok(Prepared {
        project,
        profile,
        setup,
        graph,
        plan,
        out_dir,
    })
}

/// The memory budget of a build: the profile's, else half the RAM.
fn build_budget(profile: &BuildProfile) -> u64 {
    profile.mem_budget.unwrap_or_else(default_limit)
}

/// The graph snapshot and the build plan of a project with a resolved profile and setup.
fn plan_project(
    project: &Project,
    profile: &BuildProfile,
    setup: &Setup,
    project_path: &Path,
) -> Result<(GraphSnapshot, BuildPlan), CliError> {
    let graph = GraphSnapshot::new(project.graph.clone(), 0);
    let plan = BuildPlan::new(&build_input(project, &graph, profile, setup))
        .map_err(|e| CliError::Usage(format!("{}: {e}", project_path.display())))?;
    Ok((graph, plan))
}

fn build_input<'a>(
    project: &Project,
    graph: &'a GraphSnapshot,
    profile: &'a BuildProfile,
    setup: &'a Setup,
) -> BuildInput<'a> {
    BuildInput {
        engine: setup.exec.engine(),
        graph,
        world: project.world.clone(),
        resources: project.resource_table(),
        profile,
        threads: setup.threads,
        compute: setup.compute.clone(),
        budget: build_budget(profile),
        variant: 0,
    }
}

/// The memory check of a planned build: what it needs, what is free, and when that is too little
/// the largest sizes that fit (`smaller`).
pub fn memory_json(p: &Prepared) -> Value {
    let e = &p.plan.estimate;
    let (needed, free, refused) = match memory_check(e, Memory::read(), false) {
        Preflight::Ok { needed, free } => (needed, free, false),
        Preflight::Refused { needed, free } => (needed, Some(free), true),
    };
    let smaller = match free.filter(|_| refused) {
        Some(room) => smaller_builds(
            &build_input(&p.project, &p.graph, &p.profile, &p.setup),
            room,
        ),
        None => Vec::new(),
    };
    json!({
        "needed": needed,
        "free": free,
        "refused": refused,
        "node": e.largest_node,
        "smaller": smaller.iter().map(|s| json!({
            "res": s.res,
            "context_res": s.context_res,
            "needed": s.least_bytes,
            "changes": if s.res == p.profile.res { "context_res" } else { "res" },
        })).collect::<Vec<_>>(),
    })
}

/// The refused check of [`memory_json`] for people.
pub fn memory_text(v: &Value) -> String {
    let size = |key: &str| gib(v[key].as_u64().unwrap_or(0));
    let mut s = format!(
        "not enough memory: this build needs {}, and {} is free. {} needs the most.",
        size("needed"),
        size("free"),
        v["node"].as_str().unwrap_or("One node"),
    );
    let forms: Vec<String> = (v["smaller"].as_array().into_iter().flatten())
        .map(|f| match f["changes"] == "res" {
            true => format!("--res {}", f["res"]),
            false => format!("--context-res {}", f["context_res"]),
        })
        .collect();
    if forms.is_empty() {
        s.push_str(" Close other programs.");
    } else {
        s.push_str(&format!(" This fits: {}.", forms.join(" or ")));
    }
    s.push_str(" To build anyway, use --force.");
    s
}

/// Plans `project` (a seed variant of the prepared one) with the prepared profile and setup,
/// to be built into `out_dir`. The kernel self-test of [`prepare`] still holds: a variant has
/// the same node types.
pub fn replan(
    p: &mut Prepared,
    project: Project,
    out_dir: PathBuf,
    project_path: &Path,
) -> Result<(), CliError> {
    let (graph, plan) = plan_project(&project, &p.profile, &p.setup, project_path)?;
    p.project = project;
    p.graph = graph;
    p.plan = plan;
    p.out_dir = out_dir;
    Ok(())
}

/// Reads a project file. The CLI loads it on the main thread, before the setup exists, because
/// the setup's threads and compute policy can come from a profile saved in the project.
pub fn load_project(path: &Path) -> Result<Project, CliError> {
    let loaded =
        Project::load(path).map_err(|e| CliError::Usage(format!("{}: {e}", path.display())))?;
    for w in &loaded.report.warnings {
        eprintln!("terrane: {}: {w}", path.display());
    }
    for p in &loaded.report.resource_problems {
        eprintln!("terrane: {}: {p:?}", path.display());
    }
    Ok(loaded.project)
}

/// The profile of a build: `--profile-json`, a saved profile, a built-in profile or
/// [`DEFAULT_PROFILE`] at the image size of the project, with the overrides of `pargs` applied
/// and checked.
pub fn resolve_profile(project: &Project, pargs: &ProfileArgs) -> Result<BuildProfile, CliError> {
    let mut p = match (&pargs.profile_json, &pargs.profile) {
        (Some(file), _) => profile_from_file(file)?,
        (None, Some(name)) => named_profile(project, name)?,
        // no profile is named: the image size of the project counts, not the one of the default
        (None, None) => {
            let mut p = named_profile(project, DEFAULT_PROFILE)?;
            p.res = stored_width(&project.settings).unwrap_or(p.res);
            p
        }
    };
    if let Some(r) = pargs.res {
        p.res = r;
    }
    if let Some(t) = pargs.tile {
        p.tile = t;
    }
    if let Some(c) = pargs.context_res {
        p.context_res = c;
    }
    if let Some(b) = pargs.mem_budget {
        p.mem_budget = Some(b);
    }
    let problems = p.problems();
    if problems.is_empty() {
        Ok(p)
    } else {
        Err(CliError::Usage(format!(
            "profile `{}`: {}",
            p.name,
            problems.join(" ")
        )))
    }
}

fn profile_from_file(file: &Path) -> Result<BuildProfile, CliError> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| CliError::Usage(format!("{}: {e}", file.display())))?;
    BuildProfile::from_json(&text).map_err(|e| CliError::Usage(format!("{}: {e}", file.display())))
}

/// The profiles saved in the project (setting [`profile::PROFILES_SETTING`]); entries that do
/// not parse are skipped with a log line.
pub fn saved_profiles(project: &Project) -> Vec<BuildProfile> {
    let (profiles, skipped) = profile::saved_profiles(&project.settings);
    for msg in skipped {
        eprintln!("terrane: {msg}");
    }
    profiles
}

/// A saved profile of the project by name, else a built-in profile.
fn named_profile(project: &Project, name: &str) -> Result<BuildProfile, CliError> {
    saved_profiles(project)
        .into_iter()
        .find(|p| p.name == name)
        .or_else(|| BuildProfile::built_in_named(name))
        .ok_or_else(|| {
            let names: Vec<String> = saved_profiles(project)
                .into_iter()
                .map(|p| p.name)
                .chain(BuildProfile::built_in().into_iter().map(|p| p.name))
                .collect();
            CliError::Usage(format!(
                "no build profile `{name}`; known: {}",
                names.join(", ")
            ))
        })
}

/// The evaluation flags of a build: command-line flags win; otherwise the profile's threads and
/// compute policy ("Auto after benchmark" opens the GPU as Auto, see [`apply_bench_rule`]).
pub fn effective_flags(flags: &EvalFlags, profile: &BuildProfile) -> EvalFlags {
    let threads = flags.threads.or(match profile.threads {
        ThreadSetting::Inherit => None,
        t => Some(t),
    });
    let compute = flags.compute.or(match profile.compute {
        ProfileCompute::Inherit => None,
        ProfileCompute::AutoAfterBenchmark | ProfileCompute::Auto => Some(ComputePolicy::Auto),
        ProfileCompute::CpuOnly => Some(ComputePolicy::CpuOnly),
        ProfileCompute::GpuPreferred => Some(ComputePolicy::GpuPreferred),
    });
    EvalFlags {
        threads,
        compute,
        ..flags.clone()
    }
}

/// "Auto after benchmark" without a stored benchmark report: the build runs on the CPU, with
/// one log line. `--compute` on the command line overrides the profile.
fn apply_bench_rule(setup: &mut Setup, flags: &EvalFlags, profile: &BuildProfile) {
    let rule = flags.compute.is_none() && profile.compute == ProfileCompute::AutoAfterBenchmark;
    if rule && setup.compute.is_some() && !setup.bench_report {
        setup.compute = None;
        setup.policy = ComputePolicy::CpuOnly;
        setup.notes.push(
            "compute: no `terrane gpu bench` report for this adapter; the profile (Auto after \
             benchmark) builds on the CPU"
                .into(),
        );
    }
}

/// The Output nodes a build writes (for the kernel self-test before planning).
fn output_nodes(project: &Project, reg: &Registry, profile: &BuildProfile) -> Vec<NodeId> {
    if !profile.outputs.is_empty() {
        return profile.outputs.clone();
    }
    project
        .graph
        .nodes
        .iter()
        .filter(|(_, n)| {
            !n.bypass
                && reg
                    .spec(&n.type_id)
                    .is_some_and(|s| s.tags.contains(&OUTPUT_TAG))
        })
        .map(|(id, _)| *id)
        .collect()
}

/// The output folder: `--out`, else the profile's template in the project's folder.
pub fn out_dir(project_path: &Path, profile: &BuildProfile, out: Option<&Path>) -> PathBuf {
    if let Some(o) = out {
        return o.to_path_buf();
    }
    let stem = project_path
        .file_stem()
        .map_or_else(|| "project".into(), |s| s.to_string_lossy().into_owned());
    let base = project_path.parent().unwrap_or_else(|| Path::new("."));
    base.join(profile.out_dir_for(&stem))
}

/// SIGINT (Ctrl-C) and SIGTERM set the cancel flag of the build.
fn cancel_on_signals(cancel: &CancelToken) -> Result<(), CliError> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    for sig in [SIGINT, SIGTERM] {
        signal_hook::flag::register(sig, cancel.flag())
            .map_err(|e| CliError::Failed(format!("cannot watch signal {sig}: {e}")))?;
    }
    Ok(())
}

/// Maps a driver error to a CLI error: a refused preflight is exit code 3.
pub fn build_error(e: BuildError) -> CliError {
    match e {
        BuildError::Preflight { .. } | BuildError::Memory { .. } => {
            CliError::Refused(e.to_string())
        }
        other => CliError::Failed(other.to_string()),
    }
}

/// The exit status of a finished run: cancelled is exit code 2, a GPU stop exit code 1.
pub fn outcome_result(o: &BuildOutcome) -> Result<(), CliError> {
    match o {
        BuildOutcome::Complete => Ok(()),
        BuildOutcome::Cancelled => Err(CliError::Cancelled),
        BuildOutcome::Stopped(msg) => Err(CliError::Failed(format!(
            "the build stopped (resume with --resume): {msg}"
        ))),
    }
}

/// The name of an outcome in JSON.
pub fn outcome_name(o: &BuildOutcome) -> &'static str {
    match o {
        BuildOutcome::Complete => "complete",
        BuildOutcome::Cancelled => "cancelled",
        BuildOutcome::Stopped(_) => "stopped",
    }
}

/// One build event as a JSON progress object.
pub fn event_json(e: &BuildEvent) -> Value {
    match e {
        BuildEvent::Phase(p) => json!({"event": "phase", "phase": p}),
        BuildEvent::Tile {
            layer,
            tx,
            ty,
            state,
            done,
            total,
        } => json!({
            "event": "tile",
            "layer": layer,
            "tx": tx,
            "ty": ty,
            "state": match state { TileState::Skipped => "skipped", TileState::Done => "done" },
            "done": done,
            "total": total,
        }),
        BuildEvent::Notice(m) => json!({"event": "notice", "message": m}),
        BuildEvent::Work {
            node,
            nodes_done,
            nodes,
            tiles,
        } => json!({
            "event": "work",
            "node": node,
            "nodes_done": nodes_done,
            "nodes": nodes,
            "tiles": tiles,
        }),
        BuildEvent::Nodes(nodes) => {
            let node = |(id, run, percent): &(NodeId, NodeRun, u8)| json!([id.0, run, percent]);
            json!({"event": "nodes", "nodes": nodes.iter().map(node).collect::<Vec<_>>()})
        }
        BuildEvent::Busy(nodes) => {
            json!({"event": "busy", "nodes": nodes.iter().map(|n| n.0).collect::<Vec<_>>()})
        }
    }
}

/// The `start` progress object: the plan in short, and what it expects.
fn start_json(p: &Prepared) -> Value {
    let e = &p.plan.estimate;
    let (disk_needed, disk_free) = match preflight(e, &p.out_dir, false) {
        Preflight::Ok { needed, free } => (needed, free),
        Preflight::Refused { needed, free } => (needed, Some(free)),
    };
    json!({
        "event": "start",
        "profile": p.profile.name,
        "res": p.profile.res,
        "tile": p.plan.tile_px,
        "region_px": [p.plan.region.w, p.plan.region.h],
        "tiles": p.plan.tiles.len(),
        "layers": p.plan.layers().count(),
        "threads": p.setup.threads,
        "backend": p.setup.backend_name(),
        "out_dir": p.out_dir.display().to_string(),
        "estimate_seconds": e.seconds,
        "nodes": p.plan.nodes.len(),
        "workers": e.workers,
        "memory_needed": e.least_bytes,
        "memory_peak": e.peak_bytes,
        "memory_budget": e.budget,
        "disk_needed": disk_needed,
        "disk_free": disk_free,
    })
}

/// The summary of a run (stdout, or the `done` progress object).
pub fn summary_json(p: &Prepared, r: &BuildReport) -> Value {
    json!({
        "outcome": outcome_name(&r.outcome),
        "message": match &r.outcome { BuildOutcome::Stopped(m) => Some(m.clone()), _ => None },
        "project": p.project.name,
        "profile": p.profile.name,
        "res": p.profile.res,
        "out_dir": p.out_dir.display().to_string(),
        "manifest": r.manifest.as_ref().map(|m| m.display().to_string()),
        "files": r.files.iter().map(|f| f.rel.clone()).collect::<Vec<_>>(),
        "tiles_total": r.tiles_total,
        "tiles_written": r.tiles_written,
        "tiles_skipped": r.tiles_skipped,
        "fallbacks": r.fallbacks.len(),
        "notices": r.notices,
        "threads": p.setup.threads,
        "backend": p.setup.backend_name(),
        "elapsed_s": r.elapsed.as_secs_f64(),
        "peak_scratch_bytes": r.peak_scratch_bytes,
    })
}

/// Writes one JSON object as a line on stdout. A failed write (a closed pipe) is reported once
/// on stderr; the build goes on, because the journal and the manifest hold the result.
pub fn print_line(v: &Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{v}").and_then(|()| out.flush()).is_err() {
        static WARNED: AtomicU64 = AtomicU64::new(0);
        if WARNED.fetch_add(1, Ordering::Relaxed) == 0 {
            eprintln!("terrane: cannot write progress to stdout");
        }
    }
}

fn json_sink() -> EventSink {
    Arc::new(|e: &BuildEvent| print_line(&event_json(e)))
}

/// Text progress on stderr: phases, notices, and a line per [`TEXT_PROGRESS_STEP_PERCENT`].
fn text_sink() -> EventSink {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    Arc::new(move |e: &BuildEvent| match e {
        BuildEvent::Phase(p) => eprintln!("terrane: build: {p}"),
        BuildEvent::Notice(m) => eprintln!("terrane: {m}"),
        BuildEvent::Work {
            node,
            nodes_done,
            nodes,
            ..
        } => eprintln!("terrane: build: {node} ({nodes_done} of {nodes} nodes are ready)"),
        BuildEvent::Nodes(_) | BuildEvent::Busy(_) => {}
        BuildEvent::Tile { done, total, .. } => {
            let step = progress_step(*done, *total);
            if last.swap(step, Ordering::Relaxed) != step {
                eprintln!("terrane: build: {done} of {total} tiles");
            }
        }
    })
}

/// The progress step of `done` of `total` tiles (0 ... 100 / [`TEXT_PROGRESS_STEP_PERCENT`]).
pub fn progress_step(done: u64, total: u64) -> u64 {
    done.saturating_mul(100) / total.max(1) / TEXT_PROGRESS_STEP_PERCENT
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_refused_build_says_what_fits() {
        let gib = |n: u64| n << 30;
        let mut v = json!({"needed": gib(12), "free": gib(9), "node": "Volcano", "smaller": [
            {"res": 4096, "context_res": 4096, "changes": "res"},
            {"res": 8192, "context_res": 2048, "changes": "context_res"}
        ]});
        let start = "not enough memory: this build needs 12.0 GiB, and 9.0 GiB is free. Volcano \
                     needs the most.";
        assert_eq!(
            memory_text(&v),
            format!(
                "{start} This fits: --res 4096 or --context-res 2048. To build anyway, use --force."
            )
        );
        v["smaller"] = json!([]);
        assert_eq!(
            memory_text(&v),
            format!("{start} Close other programs. To build anyway, use --force.")
        );
    }

    fn project_with_saved(profiles: Value) -> Project {
        let mut p = Project::default();
        p.settings
            .insert(profile::PROFILES_SETTING.into(), profiles);
        p
    }

    #[test]
    fn default_and_built_in_profiles() {
        let p = resolve_profile(&Project::default(), &ProfileArgs::default()).unwrap();
        assert_eq!(p.name, DEFAULT_PROFILE);
        let a = ProfileArgs {
            profile: Some("Final 8K".into()),
            res: Some(64),
            tile: Some(32),
            context_res: Some(64),
            mem_budget: Some(1 << 30),
            ..ProfileArgs::default()
        };
        let p = resolve_profile(&Project::default(), &a).unwrap();
        assert_eq!(
            (p.name.as_str(), p.res, p.tile, p.context_res),
            ("Final 8K", 64, 32, 64)
        );
        assert_eq!(p.mem_budget, Some(1 << 30));
    }

    #[test]
    fn the_image_size_of_the_project_counts_when_no_profile_is_named() {
        let mut doc = project_with_saved(json!([{"name": "Mine", "res": 256}]));
        doc.settings.insert("image_width".into(), json!(800));
        let res = |a: ProfileArgs| resolve_profile(&doc, &a).unwrap().res;
        assert_eq!(res(ProfileArgs::default()), 800);
        assert_eq!(
            res(ProfileArgs {
                res: Some(64),
                ..ProfileArgs::default()
            }),
            64
        );
        assert_eq!(
            res(ProfileArgs {
                profile: Some("Mine".into()),
                ..ProfileArgs::default()
            }),
            256
        );
    }

    #[test]
    fn saved_profiles_win_over_built_ins_and_bad_ones_are_named() {
        let doc = project_with_saved(json!([
            {"name": "Draft 1K", "res": 128},
            {"name": "Mine", "res": 256, "tile": 64},
            {"name": 5}
        ]));
        assert_eq!(saved_profiles(&doc).len(), 2);
        let draft = resolve_profile(&doc, &ProfileArgs::default()).unwrap();
        assert_eq!(draft.res, 128);
        let mine = ProfileArgs {
            profile: Some("Mine".into()),
            ..ProfileArgs::default()
        };
        assert_eq!(resolve_profile(&doc, &mine).unwrap().tile, 64);
        let missing = ProfileArgs {
            profile: Some("Nope".into()),
            ..ProfileArgs::default()
        };
        let e = resolve_profile(&doc, &missing).unwrap_err().to_string();
        assert!(e.contains("Mine") && e.contains("World 256K"), "{e}");
    }

    #[test]
    fn profile_file_and_bad_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("p.json");
        std::fs::write(&f, r#"{"name": "File", "res": 96, "tile": 48}"#).unwrap();
        let a = ProfileArgs {
            profile_json: Some(f.clone()),
            ..ProfileArgs::default()
        };
        let p = resolve_profile(&Project::default(), &a).unwrap();
        assert_eq!((p.res, p.tile), (96, 48));
        let bad = ProfileArgs { res: Some(3), ..a };
        let e = resolve_profile(&Project::default(), &bad).unwrap_err();
        assert!(matches!(e, CliError::Usage(_)), "{e}");
        std::fs::write(&f, "{").unwrap();
        let broken = ProfileArgs {
            profile_json: Some(f),
            ..ProfileArgs::default()
        };
        assert!(resolve_profile(&Project::default(), &broken).is_err());
    }

    #[test]
    fn flags_win_over_the_profile() {
        let profile = BuildProfile {
            threads: ThreadSetting::Count(2),
            compute: ProfileCompute::CpuOnly,
            ..BuildProfile::default()
        };
        let f = effective_flags(&EvalFlags::default(), &profile);
        assert_eq!(f.threads, Some(ThreadSetting::Count(2)));
        assert_eq!(f.compute, Some(ComputePolicy::CpuOnly));
        let given = EvalFlags {
            threads: Some(ThreadSetting::Count(1)),
            compute: Some(ComputePolicy::GpuPreferred),
            ..EvalFlags::default()
        };
        let f = effective_flags(&given, &profile);
        assert_eq!(f.threads, Some(ThreadSetting::Count(1)));
        assert_eq!(f.compute, Some(ComputePolicy::GpuPreferred));
        let inherit = effective_flags(&EvalFlags::default(), &BuildProfile::default());
        assert_eq!((inherit.threads, inherit.compute), (None, None));
        let bench = BuildProfile {
            compute: ProfileCompute::AutoAfterBenchmark,
            ..BuildProfile::default()
        };
        assert_eq!(
            effective_flags(&EvalFlags::default(), &bench).compute,
            Some(ComputePolicy::Auto)
        );
    }

    #[test]
    fn out_dir_from_template_or_flag() {
        let p = BuildProfile::new("Draft 1K", 1024, 1024);
        assert_eq!(
            out_dir(Path::new("/w/alps.terrane"), &p, None),
            PathBuf::from("/w/alps-Draft 1K")
        );
        assert_eq!(
            out_dir(Path::new("alps.terrane"), &p, Some(Path::new("o"))),
            PathBuf::from("o")
        );
    }

    #[test]
    fn exit_codes_of_outcomes_and_errors() {
        assert!(outcome_result(&BuildOutcome::Complete).is_ok());
        assert_eq!(
            outcome_result(&BuildOutcome::Cancelled)
                .unwrap_err()
                .exit_code(),
            crate::EXIT_CANCELLED
        );
        assert_eq!(
            outcome_result(&BuildOutcome::Stopped("x".into()))
                .unwrap_err()
                .exit_code(),
            crate::EXIT_ERROR
        );
        let refused = build_error(BuildError::Preflight { needed: 2, free: 1 });
        assert_eq!(refused.exit_code(), crate::EXIT_PREFLIGHT);
        assert_eq!(
            build_error(BuildError::KeyChanged).exit_code(),
            crate::EXIT_ERROR
        );
    }

    #[test]
    fn events_as_json_and_text_steps() {
        let t = event_json(&BuildEvent::Tile {
            layer: "n1-height".into(),
            tx: 1,
            ty: 2,
            state: TileState::Skipped,
            done: 3,
            total: 4,
        });
        assert_eq!(t["event"], "tile");
        assert_eq!(t["state"], "skipped");
        assert_eq!((t["tx"].as_u64(), t["done"].as_u64()), (Some(1), Some(3)));
        let nodes = vec![
            (NodeId(3), NodeRun::Running, 40),
            (NodeId(9), NodeRun::Waiting, 0),
        ];
        assert_eq!(
            event_json(&BuildEvent::Nodes(nodes)),
            json!({"event": "nodes", "nodes": [[3, "running", 40], [9, "waiting", 0]]})
        );
        assert_eq!(event_json(&BuildEvent::Phase("sweep"))["phase"], "sweep");
        assert_eq!(event_json(&BuildEvent::Notice("n".into()))["message"], "n");
        assert_eq!(progress_step(0, 10), 0);
        assert_eq!(progress_step(5, 10), 5);
        assert_eq!(progress_step(10, 10), 10);
        assert_eq!(progress_step(1, 0), 10);
    }
}
