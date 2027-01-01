//! `terrane bench` (plan 5 "CLI", 2.10). Owner: B4.
//!
//! Measures every node of a project on this machine, on the CPU and, when a GPU setup exists,
//! on the GPU: `terrane bench <project> [--node SEL] [--res N] [--repeat N]` plus the global
//! evaluation flags. `terrane bench --check all` runs the performance check of debug mode
//! ([`terrane_core::perf_check`]).
//!
//! Method: the targets (`--node`, else every node whose outputs nothing reads) are evaluated on
//! the whole world at `--res` pixels (one direct request, so at most 4096) with the cache
//! bypassed, `--repeat` times per backend. The
//! evaluator's step timings give each node's own computed time in a request (its inputs are
//! computed by their own steps), so one request times the whole upstream. A node's time is the
//! fastest of its runs (the least disturbed one); `ns_per_px` divides it by the request pixels.
//! The GPU pass forces "GPU preferred" (the cost test is skipped) after the kernel self-test;
//! nodes without a GPU kernel, or whose kernel failed, report the CPU backend there. The result
//! is one JSON object on stdout.

use crate::cmd::eval::{eval_error, find_node, load_project, pick_port, selftest_kernels};
use crate::{CliError, EvalFlags, Setup, emit, registry};
use clap::Args;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use terrane_core::eval::request::{CancelToken, DEFAULT_CONTEXT_RES, DIRECT_MAX_PX, EvalOpts};
use terrane_core::gpu::types::{ComputePolicy, GpuSetup};
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeId, PortRef};
use terrane_core::perf_check::{self, Board, CHECKS, Check, CheckResult, Config, SIZES, SizeRun};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Default bench resolution in pixels across the world.
pub const DEFAULT_RES: u32 = 512;
/// Default number of runs per backend.
pub const DEFAULT_REPEAT: u32 = 3;
/// Nanoseconds in a millisecond.
const NS_PER_MS: f64 = 1e6;

/// `terrane bench`.
#[derive(Args, Debug)]
#[command(
    about = "Measure every node of a project on the CPU and the GPU.",
    long_about = "Measure the nodes of a project on this machine: each target is evaluated on \
    the whole world with the cache bypassed, --repeat times on the CPU and (with a usable GPU) \
    on the GPU. Prints one JSON object with each node's fastest time and ns per pixel on both \
    backends."
)]
pub struct BenchArgs {
    /// The project file (`.terrane`).
    #[arg(required_unless_present = "check")]
    pub project: Option<PathBuf>,
    /// Run the performance check of debug mode in place of a project: the name of one check, or
    /// `all`. Prints a table on stderr and JSON on stdout.
    #[arg(long, value_name = "NAME|all", conflicts_with_all = ["project", "node", "repeat"])]
    pub check: Option<String>,
    /// The node to measure (id, label or type id, optional `:port`) with its upstream.
    /// Default: every node whose outputs nothing reads.
    #[arg(long, value_name = "SEL")]
    pub node: Option<String>,
    /// Pixels across the world width (1 ... 4096; one direct request). Default: 512; with
    /// --check 512, 1024 and, on a fast computer with enough free memory, 2048.
    #[arg(long, value_name = "PX")]
    pub res: Option<u32>,
    /// Runs per backend (the fastest counts).
    #[arg(long, value_name = "N", default_value_t = DEFAULT_REPEAT)]
    pub repeat: u32,
    #[command(flatten)]
    pub flags: EvalFlags,
}

impl BenchArgs {
    fn res(&self) -> u32 {
        self.res.unwrap_or(DEFAULT_RES)
    }
}

/// One node's fastest computed time and backend on one backend pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeTime {
    pub best: Option<Duration>,
    /// Backend tags the node's steps ran on (`cpu`, `gpu/...`).
    pub backends: BTreeSet<String>,
}

/// Runs `terrane bench`.
pub fn main(a: &BenchArgs) -> Result<(), CliError> {
    if a.repeat == 0 || !(1..=DIRECT_MAX_PX).contains(&a.res()) {
        return Err(CliError::Usage(format!(
            "--repeat must be 1 or more and --res 1 ... {DIRECT_MAX_PX}"
        )));
    }
    let reg = registry();
    let setup = Setup::from_flags(&a.flags, &reg)?;
    for n in &setup.notes {
        eprintln!("terrane: {n}");
    }
    if let Some(name) = &a.check {
        return check(name, a.res, &setup, reg);
    }
    let path = a.project.as_deref().unwrap_or(Path::new(""));
    let project = load_project(&setup, path)?;
    let targets = targets(&reg, &project.graph, a.node.as_deref())?;
    let cpu = measure(&setup, &project, &targets, a, None)?;
    let gpu = match &setup.compute {
        Some(s) => {
            for t in &targets {
                selftest_kernels(&project, &setup, t.node);
            }
            Some(measure(&setup, &project, &targets, a, Some(preferred(s)))?)
        }
        None => None,
    };
    let px = project.world.grid_region(a.res()).pixel_count();
    let v = bench_json(&project, &setup, a, px, &cpu, gpu.as_ref());
    emit(&format!("{v}\n"))
}

/// `--check`: the fixed projects of [`perf_check`].
fn check(name: &str, res: Option<u32>, setup: &Setup, reg: Arc<Registry>) -> Result<(), CliError> {
    let chosen = |c: &&Check| name.eq_ignore_ascii_case("all") || name.eq_ignore_ascii_case(c.name);
    let checks: Vec<&Check> = CHECKS.iter().filter(chosen).collect();
    if checks.is_empty() {
        let names: Vec<&str> = CHECKS.iter().map(|c| c.name).collect();
        return Err(CliError::Usage(format!(
            "no check `{name}`: use all, {}",
            names.join(", ")
        )));
    }
    let cfg = Config {
        threads: setup.threads,
        compute: setup.compute.clone(),
        sizes: res.map_or(SIZES.to_vec(), |r| vec![r]),
        reg,
    };
    let (board, cancel) = (Board::default(), CancelToken::new());
    let mut all = Vec::new();
    for c in checks {
        if setup.compute.is_some() {
            let p = c.project(&cfg.reg).map_err(CliError::Failed)?;
            for t in targets(&cfg.reg, &p.graph, None)? {
                selftest_kernels(&p, setup, t.node);
            }
        }
        let r = perf_check::run(c, &cfg, &board, &cancel);
        eprintln!("{}", r.table());
        all.push(check_json(&r));
    }
    let gpu = setup.compute.as_ref();
    let v = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "threads": setup.threads,
        "gpu": gpu.map(|s| s.executor.caps().adapter_name.clone()),
        "checks": all,
    });
    emit(&format!("{v}\n"))
}

fn check_json(r: &CheckResult) -> Value {
    let run = |r: &SizeRun| {
        let nodes = r.nodes.iter().map(|n| {
            let backend = if n.gpu { "gpu" } else { "cpu" };
            json!({"id": n.id.0, "label": n.label, "ms": n.ms, "backend": backend})
        });
        json!({
            "res": r.res,
            "end": r.end.text(),
            "ms": r.total_ms,
            "highest_memory": r.highest,
            "nodes": nodes.collect::<Vec<_>>(),
        })
    };
    json!({"name": r.name, "runs": r.runs.iter().map(run).collect::<Vec<_>>()})
}

/// The GPU setup of the GPU pass: "GPU preferred", so every node with a kernel runs on it.
fn preferred(s: &GpuSetup) -> GpuSetup {
    GpuSetup {
        policy: ComputePolicy::GpuPreferred,
        ..s.clone()
    }
}

/// The requests to time: `--node`, or every node with outputs that no node with outputs reads.
pub fn targets(
    reg: &Registry,
    doc: &GraphDoc,
    sel: Option<&str>,
) -> Result<Vec<PortRef>, CliError> {
    if let Some(sel) = sel {
        let (id, port) = find_node(doc, sel)?;
        let port = pick_port(reg, doc, id, port.as_deref())?;
        return Ok(vec![PortRef::new(id, &port)]);
    }
    let first_port = |id: NodeId| pick_port(reg, doc, id, None).ok();
    let read: BTreeSet<NodeId> = doc
        .edges
        .iter()
        .filter(|e| first_port(e.to.node).is_some())
        .map(|e| e.from.node)
        .collect();
    let sinks: Vec<PortRef> = doc
        .nodes
        .keys()
        .filter(|id| !read.contains(id))
        .filter_map(|id| first_port(*id).map(|p| PortRef::new(*id, &p)))
        .collect();
    if sinks.is_empty() {
        return Err(CliError::Usage(
            "the project has no node with an output to measure".into(),
        ));
    }
    Ok(sinks)
}

/// One backend pass: every target `--repeat` times; the fastest computed time per node.
fn measure(
    setup: &Setup,
    project: &Project,
    targets: &[PortRef],
    a: &BenchArgs,
    compute: Option<GpuSetup>,
) -> Result<BTreeMap<NodeId, NodeTime>, CliError> {
    let opts = EvalOpts {
        world: project.world.clone(),
        resources: project.resource_table(),
        threads: Some(setup.threads),
        compute,
        bypass_cache: true,
        ..EvalOpts::build(DEFAULT_CONTEXT_RES)
    };
    let snap = GraphSnapshot::new(project.graph.clone(), 0);
    let region = project.world.grid_region(a.res());
    let mut times: BTreeMap<NodeId, NodeTime> = BTreeMap::new();
    for _ in 0..a.repeat {
        for t in targets {
            let out = setup
                .exec
                .evaluate(&snap, t, region, &opts, &CancelToken::new());
            out.result.map_err(eval_error)?;
            merge_run(&mut times, &out.report.timings, &out.exec.backends);
        }
    }
    Ok(times)
}

/// Adds one request: per node the sum of its computed steps, kept when faster than before.
pub fn merge_run(
    times: &mut BTreeMap<NodeId, NodeTime>,
    timings: &[terrane_core::eval::request::StepTiming],
    backends: &BTreeMap<NodeId, BTreeSet<terrane_core::eval::backend::BackendTag>>,
) {
    let mut run: BTreeMap<NodeId, Duration> = BTreeMap::new();
    for t in timings.iter().filter(|t| !t.cached) {
        *run.entry(t.node).or_default() += t.time;
    }
    for (node, d) in run {
        let e = times.entry(node).or_default();
        e.best = Some(e.best.map_or(d, |b| b.min(d)));
        for tag in backends.get(&node).into_iter().flatten() {
            e.backends.insert(tag.to_string());
        }
    }
}

fn time_json(t: Option<&NodeTime>, px: u64) -> Value {
    match t.and_then(|t| t.best.map(|b| (t, b))) {
        Some((t, best)) => {
            let ms = best.as_secs_f64() * 1e3;
            json!({
                "ms": ms,
                "ns_per_px": ms * NS_PER_MS / px.max(1) as f64,
                "backend": t.backends.iter().cloned().collect::<Vec<_>>().join(","),
            })
        }
        None => Value::Null,
    }
}

/// The bench result: one row per timed node.
fn bench_json(
    project: &Project,
    setup: &Setup,
    a: &BenchArgs,
    px: u64,
    cpu: &BTreeMap<NodeId, NodeTime>,
    gpu: Option<&BTreeMap<NodeId, NodeTime>>,
) -> Value {
    let nodes: Vec<Value> = cpu
        .keys()
        .chain(gpu.into_iter().flat_map(|g| g.keys()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|id| {
            let n = project.graph.nodes.get(id);
            json!({
                "id": id.0,
                "label": n.and_then(|n| n.label.clone()),
                "type_id": n.map(|n| n.type_id.clone()),
                "cpu": time_json(cpu.get(id), px),
                "gpu": gpu.map_or(Value::Null, |g| time_json(g.get(id), px)),
            })
        })
        .collect();
    json!({
        "project": project.name,
        "res": a.res(),
        "px": px,
        "repeat": a.repeat,
        "threads": setup.threads,
        "gpu": setup.compute.as_ref().map(|s| s.executor.caps().adapter_name.clone()),
        "gpu_note": if setup.compute.is_none() {
            setup.notes.iter().rfind(|n| n.starts_with("compute:")).cloned()
        } else {
            None
        },
        "nodes": nodes,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::eval::backend::BackendTag;
    use terrane_core::eval::request::StepTiming;
    use terrane_core::region::Region;

    fn timing(node: u64, ms: u64, cached: bool) -> StepTiming {
        StepTiming {
            step: 0,
            node: NodeId(node),
            what: "eval",
            region: Region::on_grid(1.0, 0, 0, 4, 4),
            cached,
            time: Duration::from_millis(ms),
        }
    }

    #[test]
    fn fastest_run_counts_and_cached_steps_do_not() {
        let mut t = BTreeMap::new();
        let mut b = BTreeMap::new();
        b.insert(NodeId(1), BTreeSet::from([BackendTag::Cpu]));
        merge_run(
            &mut t,
            &[timing(1, 5, false), timing(1, 3, false), timing(2, 9, true)],
            &b,
        );
        merge_run(&mut t, &[timing(1, 6, false)], &b);
        assert_eq!(t[&NodeId(1)].best, Some(Duration::from_millis(6)));
        assert!(!t.contains_key(&NodeId(2)));
        assert_eq!(t[&NodeId(1)].backends, BTreeSet::from(["cpu".to_string()]));
        let j = time_json(t.get(&NodeId(1)), 1000);
        assert!((j["ns_per_px"].as_f64().unwrap() - 6000.0).abs() < 1e-6);
        assert_eq!(time_json(None, 1), Value::Null);
    }

    #[test]
    fn targets_are_the_sinks_or_the_named_node() {
        let reg = crate::registry();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/m2/N01.terrane");
        let doc = Project::load(&path).unwrap().project.graph;
        let sinks = targets(&reg, &doc, None).unwrap();
        assert!(!sinks.is_empty());
        // N01: the Output node (13) and the unconnected Constant, Invert and Convert
        let ids: Vec<NodeId> = sinks.iter().map(|p| p.node).collect();
        assert_eq!(ids, [NodeId(3), NodeId(11), NodeId(12), NodeId(13)]);
        let one = targets(&reg, &doc, Some("Noise")).unwrap();
        assert_eq!(one.len(), 1);
        assert!(targets(&reg, &doc, Some("nope")).is_err());
    }
}
