//! `terrane`: the headless CLI (plan 5 "CLI", 2.9, 2.10). Owner: E9 (skeleton, `eval`, `info`,
//! `nodes`); the other subcommands are declared here as stubs for their owners.
//!
//! Exit codes (plan 5): 0 done, 1 error, 2 cancelled, 3 preflight refused. Usage errors exit 1,
//! not clap's default 2, because 2 means "cancelled".
//!
//! `main` resolves the thread plan through `eval/threads.rs` (Auto = all cores for a CLI started
//! by hand), builds the rayon global pool with one thread, and [`Setup::from_flags`] creates the
//! process's one evaluation pool (`EvalPool::for_plan`), its IO threads (`terrane-io-N`) and one
//! engine and executor (one GPU lane) kept for the whole run. With the cargo feature `gpu` and a
//! compute policy other than `cpu` it opens the GPU executor of `terrane-gpu` with the kernels of
//! `terrane-gpu-kernels`, and hands it the same evaluation pool for kernels' CPU parts
//! (`gx.cpu`). Without the feature (or without a usable adapter) everything runs on the CPU and
//! one log line says so.
//!
//! With `TERRANE_THREAD_REPORT=1` `terrane eval` prints the names of its threads on stderr after
//! the evaluation (`terrane: thread names: a,b,...`); the end-to-end tests use it to check that
//! only the named threads of plan 2.9 exist.

mod cmd;

use clap::{Args, Parser, Subcommand};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use terrane_core::eval::budget::{Budget, default_limit};
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::threads::{
    EVAL_PREFIX, EvalPool, IoThreads, Role, ThreadPlan, ThreadRequest, ThreadSetting,
    available_cores, init_global_pool, process_thread_names,
};
use terrane_core::gpu::types::{ComputePolicy, GpuSetup, SelfTest};
use terrane_core::registry::Registry;

/// Exit code: done.
pub const EXIT_OK: i32 = 0;
/// Exit code: an error (also usage errors and commands that are not written yet).
pub const EXIT_ERROR: i32 = 1;
/// Exit code: cancelled.
pub const EXIT_CANCELLED: i32 = 2;
/// Exit code: a preflight check refused the run.
pub const EXIT_PREFLIGHT: i32 = 3;

/// Environment variable for the compute policy when `--compute` is not given.
pub const COMPUTE_ENV: &str = "TERRANE_COMPUTE";

/// Environment variable: `1` prints the process's thread names on stderr after the command.
pub const THREAD_REPORT_ENV: &str = "TERRANE_THREAD_REPORT";

/// An error of a command, with its exit code.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// Bad arguments or input files.
    #[error("{0}")]
    Usage(String),
    /// The command failed.
    #[error("{0}")]
    Failed(String),
    /// The run was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// A preflight check refused the run.
    #[error("refused: {0}")]
    Refused(String),
    /// The subcommand is declared but its package has not written it yet.
    #[error("`terrane {command}` is not written yet (package {owner})")]
    NotYet {
        command: &'static str,
        owner: &'static str,
    },
}

impl CliError {
    /// The process exit code of this error (plan 5).
    pub fn exit_code(&self) -> i32 {
        match self {
            CliError::Cancelled => EXIT_CANCELLED,
            CliError::Refused(_) => EXIT_PREFLIGHT,
            _ => EXIT_ERROR,
        }
    }
}

/// The global flags of every command that evaluates (`eval`, `plan`, `build`, `bench`, `render`,
/// `export`; plan 5 "CLI").
#[derive(Args, Debug, Clone, Default, PartialEq)]
pub struct EvalFlags {
    /// Evaluation threads: a number (clamped to 1 ... cores) or `auto` (all cores).
    /// Default: `TERRANE_THREADS`, else auto.
    #[arg(long, value_name = "N|auto", value_parser = parse_threads)]
    pub threads: Option<ThreadSetting>,
    /// Compute backend: auto (GPU where a kernel exists and passed its self-test), cpu, gpu
    /// (GPU preferred). Default: `TERRANE_COMPUTE`, else auto.
    #[arg(long, value_name = "auto|cpu|gpu", value_parser = parse_compute)]
    pub compute: Option<ComputePolicy>,
    /// GPU adapter by name (substring) or index. Default: `TERRANE_GPU_ADAPTER`.
    #[arg(long, value_name = "NAME|INDEX")]
    pub gpu_adapter: Option<String>,
    /// GPU memory budget, for example `512M` or `2G` (256 MiB ... 16 GiB). Default: auto.
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    pub gpu_mem: Option<u64>,
    /// Allow a software adapter (for tests). Also `TERRANE_GPU_ALLOW_SOFTWARE=1`.
    #[arg(long)]
    pub gpu_allow_software: bool,
}

/// `--threads` value parser.
pub fn parse_threads(s: &str) -> Result<ThreadSetting, String> {
    match s.parse::<ThreadSetting>() {
        Ok(ThreadSetting::Count(0)) => Err("use a number of 1 or more, or auto".into()),
        Ok(ThreadSetting::Inherit) => Err("use a number or auto".into()),
        Ok(t) => Ok(t),
        Err(e) => Err(e.to_string()),
    }
}

/// `--compute` value parser.
pub fn parse_compute(s: &str) -> Result<ComputePolicy, String> {
    ComputePolicy::parse(s)
        .ok_or_else(|| format!("unknown compute backend `{s}`: use auto, cpu or gpu"))
}

/// A byte size: a whole number with an optional suffix K, M, G, T (powers of 1024, an optional
/// trailing `B` or `iB`, any case).
pub fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim();
    let upper = t.to_ascii_uppercase();
    let core = upper
        .strip_suffix("IB")
        .or_else(|| upper.strip_suffix('B'))
        .unwrap_or(&upper);
    let (digits, shift) = match core.chars().last() {
        Some('K') => (&core[..core.len() - 1], 10),
        Some('M') => (&core[..core.len() - 1], 20),
        Some('G') => (&core[..core.len() - 1], 30),
        Some('T') => (&core[..core.len() - 1], 40),
        _ => (core, 0),
    };
    let n: u64 = digits
        .trim()
        .parse()
        .map_err(|_| format!("bad size `{s}`: use a number with K, M, G or T"))?;
    n.checked_mul(1u64 << shift)
        .ok_or_else(|| format!("size `{s}` is too large"))
}

/// Everything an evaluating command needs from the flags: the thread count, the process's one
/// evaluation pool, IO threads and executor, the GPU setup and log lines for the user.
#[derive(Clone)]
pub struct Setup {
    /// Evaluation threads T (`EvalOpts::threads`).
    pub threads: u32,
    /// The evaluation pool (T threads `terrane-eval-N`): the engine's pool for T threads, the
    /// GPU executor's pool for kernels' CPU parts, and the pool encoders run in.
    pub pool: Arc<EvalPool>,
    /// The IO threads (`terrane-io-0`, `terrane-io-1`): project loads and file writes.
    pub io: Arc<IoThreads>,
    /// The one executor of this process (its engine holds the cache and uses [`Setup::pool`]; it
    /// starts at most one GPU lane `terrane-gpu`).
    pub exec: Arc<ParallelExecutor>,
    /// Cores C of this process.
    pub cores: u32,
    /// The compute policy asked for.
    pub policy: ComputePolicy,
    /// The GPU setup; `None` runs everything on the CPU.
    pub compute: Option<GpuSetup>,
    /// One line per decision (threads, backend), printed on stderr.
    pub notes: Vec<String>,
    /// Stores a kernel self-test result on the opened executor; `None` without a GPU. Used by
    /// the interim self-test in `cmd::eval` until GP2 writes the real one.
    pub selftest: Option<SelftestStore>,
    /// The `type_id`s this setup has self-tested already.
    pub selftested: Arc<Mutex<BTreeSet<String>>>,
}

/// Stores a self-test result: `(type_id, kernel_version, result)`.
pub type SelftestStore = Arc<dyn Fn(&str, u32, SelfTest) + Send + Sync>;

impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup")
            .field("threads", &self.threads)
            .field("cores", &self.cores)
            .field("policy", &self.policy)
            .field("gpu", &self.compute.is_some())
            .finish()
    }
}

/// The IO threads and executor of a setup: `pool` becomes the engine's pool of its size.
fn runtime(
    reg: &Arc<Registry>,
    pool: &Arc<EvalPool>,
) -> Result<(Arc<IoThreads>, Arc<ParallelExecutor>), CliError> {
    let io = IoThreads::start()
        .map_err(|e| CliError::Failed(format!("cannot start the IO threads: {e}")))?;
    let engine = Engine::new(reg.clone(), Budget::new(default_limit())).with_pool(pool.clone());
    let exec = ParallelExecutor::new(Arc::new(engine));
    Ok((Arc::new(io), Arc::new(exec)))
}

fn threads_error(e: impl std::fmt::Display) -> CliError {
    CliError::Failed(format!("cannot start the evaluation threads: {e}"))
}

impl Setup {
    /// A CPU-only setup over `reg` with `threads` threads (tests and `export tempestarium`).
    pub fn cpu(reg: &Arc<Registry>, threads: u32) -> Result<Self, CliError> {
        let threads = threads.max(1);
        let pool = Arc::new(EvalPool::new(EVAL_PREFIX, threads, 0).map_err(threads_error)?);
        let (io, exec) = runtime(reg, &pool)?;
        Ok(Self {
            threads,
            pool,
            io,
            exec,
            cores: available_cores(),
            policy: ComputePolicy::CpuOnly,
            compute: None,
            notes: Vec::new(),
            selftest: None,
            selftested: Arc::default(),
        })
    }

    /// Resolve the flags: thread plan (`--threads`, then `TERRANE_THREADS`, then Auto = all
    /// cores), compute policy (`--compute`, then `TERRANE_COMPUTE`, then Auto) and, when the
    /// policy allows, the GPU executor. Starts the evaluation pool of the plan, the IO threads
    /// and the executor this process keeps until it exits.
    pub fn from_flags(flags: &EvalFlags, reg: &Arc<Registry>) -> Result<Self, CliError> {
        let mut req = ThreadRequest::from_process(Role::Cli);
        req.cli = flags.threads;
        let plan =
            ThreadPlan::for_this_machine(&req).map_err(|e| CliError::Usage(e.to_string()))?;
        let policy = match flags.compute {
            Some(p) => p,
            None => match std::env::var(COMPUTE_ENV) {
                Ok(v) if !v.trim().is_empty() => {
                    parse_compute(&v).map_err(|e| CliError::Usage(format!("{COMPUTE_ENV}: {e}")))?
                }
                _ => ComputePolicy::Auto,
            },
        };
        let mut notes = vec![format!(
            "threads: {} of {} cores ({:?})",
            plan.threads, plan.cores, plan.source
        )];
        let pool = Arc::new(EvalPool::for_plan(&plan).map_err(threads_error)?);
        let mut selftest = None;
        let compute = if policy == ComputePolicy::CpuOnly {
            notes.push("compute: CPU only".into());
            None
        } else {
            gpu_setup(flags, policy, reg, &pool, &mut notes, &mut selftest)?
        };
        let (io, exec) = runtime(reg, &pool)?;
        Ok(Self {
            threads: pool.threads(),
            pool,
            io,
            exec,
            cores: plan.cores,
            policy,
            compute,
            notes,
            selftest,
            selftested: Arc::default(),
        })
    }

    /// A short name of the active backend for summaries: `cpu` or `gpu/<adapter>`.
    pub fn backend_name(&self) -> String {
        match &self.compute {
            None => "cpu".into(),
            Some(s) => format!("gpu/{}", s.executor.caps().adapter_name),
        }
    }

    /// GPU jobs the executor has run so far (0 without a GPU). The difference over a request
    /// tells whether any node really ran on the GPU.
    pub fn gpu_jobs_run(&self) -> u64 {
        self.compute
            .as_ref()
            .map_or(0, |s| s.executor.status().jobs_run)
    }
}

/// Opens the GPU executor (feature `gpu`). `None` with a note when no usable adapter exists.
#[cfg(feature = "gpu")]
fn gpu_setup(
    flags: &EvalFlags,
    policy: ComputePolicy,
    reg: &Registry,
    pool: &Arc<EvalPool>,
    notes: &mut Vec<String>,
    selftest: &mut Option<SelftestStore>,
) -> Result<Option<GpuSetup>, CliError> {
    use terrane_core::gpu::registry::GpuRegistry;
    use terrane_gpu::adapter::{AdapterChoice, AdapterSelector};
    use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor, clamp_budget};

    let mut choice = AdapterChoice::from_env();
    if let Some(a) = &flags.gpu_adapter {
        let sel = AdapterSelector::parse(a)
            .ok_or_else(|| CliError::Usage("--gpu-adapter: give a name or an index".into()))?;
        choice = choice.with_selector(sel);
    }
    if flags.gpu_allow_software {
        choice.allow_software = true;
    }
    let opts = ExecutorOptions {
        choice,
        budget: flags.gpu_mem.map(clamp_budget),
        // kernels' CPU parts (`gx.cpu`) run in the evaluation pool, not on the GPU lane
        eval_pool: Some(pool.clone()),
        ..ExecutorOptions::default()
    };
    match WgpuExecutor::open(opts) {
        Ok(exec) => {
            let mut kernels = GpuRegistry::for_nodes(reg);
            terrane_gpu_kernels::attach(&mut kernels);
            // The trial pack's kernels (`trial.noise`, `trial.blur`) with its nodes; in unit
            // tests the pack is a dev-dependency.
            #[cfg(any(feature = "trial-nodes", test))]
            terrane_pack_trial::attach_gpu(&mut kernels);
            for p in kernels.problems() {
                notes.push(format!("compute: kernel not attached: {p}"));
            }
            let exec = Arc::new(exec);
            // GP2: the stored calibration of this adapter and driver (TERRANE_GPU_STORE or the
            // cache folder) gives the measured cost model, else the static rule.
            let installed = terrane_gpu::calibrate::install(
                &exec,
                terrane_gpu::store::GpuStore::from_env().as_ref(),
            );
            notes.push(installed.note());
            let store = exec.clone();
            *selftest = Some(Arc::new(move |t: &str, v: u32, r: SelfTest| {
                store.set_selftest(t, v, r)
            }));
            notes.push(format!(
                "compute: {policy:?} on {} ({} kernels)",
                terrane_gpu::caps::summary_line(exec.device().caps()),
                kernels.len()
            ));
            Ok(Some(GpuSetup::new(
                exec,
                Arc::new(kernels),
                policy,
                installed.cost,
            )))
        }
        Err(e) => {
            notes.push(format!("compute: no usable GPU ({e}); CPU"));
            Ok(None)
        }
    }
}

/// Without the feature `gpu`: CPU, one log line.
#[cfg(not(feature = "gpu"))]
fn gpu_setup(
    _flags: &EvalFlags,
    policy: ComputePolicy,
    _reg: &Registry,
    _pool: &Arc<EvalPool>,
    notes: &mut Vec<String>,
    _selftest: &mut Option<SelftestStore>,
) -> Result<Option<GpuSetup>, CliError> {
    notes.push(format!(
        "compute: {policy:?} asked, but this build has no GPU support (feature `gpu`); CPU"
    ));
    Ok(None)
}

/// The node registry of this build: every pack (`terrane-nodes`), plus the trial and fixture
/// nodes with the feature `trial-nodes`.
pub fn registry() -> Arc<Registry> {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    Arc::new(reg)
}

/// The cargo features this binary was built with.
pub fn features() -> Vec<&'static str> {
    let mut v = Vec::new();
    if cfg!(feature = "gpu") {
        v.push("gpu");
    }
    if cfg!(feature = "trial-nodes") {
        v.push("trial-nodes");
    }
    v
}

#[derive(Parser, Debug)]
#[command(
    name = "terrane",
    version,
    about = "Terrane: procedural terrain design, headless",
    long_about = "Terrane: procedural terrain design, headless.\n\nExit codes: 0 done, 1 error, 2 cancelled, 3 preflight refused."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Evaluate one node output to PNG/EXR (plus a hillshade), or run a node action.
    Eval(cmd::eval::EvalArgs),
    /// Show a project's world, nodes and problems, or this build's set-up.
    Info(cmd::info::InfoArgs),
    /// Print the node registry as JSON.
    Nodes(cmd::nodes::NodesArgs),
    /// Print the build plan: tiles, memory, backends and time estimate (package B4).
    Plan(PlanArgs),
    /// Build a project to files (package B4).
    Build(BuildArgs),
    /// Measure nodes on this machine (package B4).
    Bench(BenchArgs),
    /// Convert between file formats (package B4).
    Convert(RestArgs),
    /// Manage the tile cache (package B4).
    Cache(RestArgs),
    /// Palette tools (package N20).
    #[command(subcommand)]
    Palette(PaletteCommand),
    /// Render a camera view (package N20).
    Render(RenderArgs),
    /// GPU information, self-test and benchmark (package GP6).
    #[command(subcommand)]
    Gpu(GpuCommand),
    /// Exports for other programs.
    #[command(subcommand)]
    Export(ExportCommand),
}

/// `terrane plan` (owner B4).
#[derive(Args, Debug)]
pub struct PlanArgs {
    pub project: PathBuf,
    #[arg(long)]
    pub profile: Option<String>,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// `terrane build` (owner B4).
#[derive(Args, Debug)]
pub struct BuildArgs {
    pub project: PathBuf,
    /// A built-in or saved profile name.
    #[arg(long, conflicts_with = "profile_json")]
    pub profile: Option<String>,
    /// A profile as a JSON file.
    #[arg(long)]
    pub profile_json: Option<PathBuf>,
    #[arg(long)]
    pub resume: bool,
    #[arg(long)]
    pub force: bool,
    /// Progress format (`json`: JSON lines).
    #[arg(long, value_name = "json")]
    pub progress: Option<String>,
    /// Nice +10 and the idle IO class.
    #[arg(long)]
    pub low_priority: bool,
    /// Resume on another adapter or driver: run the self-test again and continue.
    #[arg(long)]
    pub accept_driver_change: bool,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// `terrane bench` (owner B4).
#[derive(Args, Debug)]
pub struct BenchArgs {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub rest: Vec<String>,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// `terrane render` (owner N20).
#[derive(Args, Debug)]
pub struct RenderArgs {
    pub project: PathBuf,
    #[arg(long)]
    pub node: Option<String>,
    #[arg(long)]
    pub out: Option<PathBuf>,
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// Arguments of a stub whose owner has not fixed them yet.
#[derive(Args, Debug)]
pub struct RestArgs {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub rest: Vec<String>,
}

#[derive(Subcommand, Debug)]
pub enum PaletteCommand {
    /// Derive palettes from an image (package N20).
    Extract(RestArgs),
}

#[derive(Subcommand, Debug)]
pub enum GpuCommand {
    /// Adapters, limits and the capability record (package GP6).
    Info,
    /// Run the GPU self-test (package GP6).
    Selftest,
    /// Measure the GPU against the CPU and store the calibration (package GP6).
    Bench {
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ExportCommand {
    /// Export a climate model input (package X1). Always evaluates on the CPU.
    Tempestarium {
        project: PathBuf,
        #[arg(long)]
        node: String,
        #[arg(long)]
        out: PathBuf,
        #[command(flatten)]
        flags: EvalFlags,
    },
}

/// Writes a command's result to stdout. A write error (a full disk, a closed pipe) is a
/// command error with exit code 1, not a panic (`println!` panics on a failed write).
pub fn emit(text: &str) -> Result<(), CliError> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| CliError::Failed(format!("cannot write the result to stdout: {e}")))
}

/// With [`THREAD_REPORT_ENV`] = `1`: the names of this process's threads on stderr.
pub fn thread_report() {
    if std::env::var(THREAD_REPORT_ENV).is_ok_and(|v| v.trim() == "1") {
        eprintln!(
            "terrane: thread names: {}",
            process_thread_names().join(",")
        );
    }
}

/// Runs a parsed command line.
pub fn run(cli: Cli) -> Result<(), CliError> {
    let not_yet = |command, owner| Err(CliError::NotYet { command, owner });
    match cli.command {
        Command::Eval(a) => {
            let reg = registry();
            let setup = Setup::from_flags(&a.flags, &reg)?;
            for n in &setup.notes {
                eprintln!("terrane: {n}");
            }
            let summary = cmd::eval::run(&a, &setup, &reg);
            // while the setup's threads are alive
            thread_report();
            emit(&format!("{}\n", summary?))?;
            Ok(())
        }
        Command::Info(a) => {
            let reg = registry();
            let io = IoThreads::start()
                .map_err(|e| CliError::Failed(format!("cannot start the IO threads: {e}")))?;
            emit(&cmd::info::run(&a, &reg, &io)?)?;
            Ok(())
        }
        Command::Nodes(a) => {
            let reg = registry();
            emit(&format!("{}\n", cmd::nodes::run(&a, &reg)?))?;
            Ok(())
        }
        Command::Plan(_) => not_yet("plan", "B4"),
        Command::Build(_) => not_yet("build", "B4"),
        Command::Bench(_) => not_yet("bench", "B4"),
        Command::Convert(_) => not_yet("convert", "B4"),
        Command::Cache(_) => not_yet("cache", "B4"),
        Command::Palette(PaletteCommand::Extract(_)) => not_yet("palette extract", "N20"),
        Command::Render(_) => not_yet("render", "N20"),
        Command::Gpu(GpuCommand::Info) => not_yet("gpu info", "GP6"),
        Command::Gpu(GpuCommand::Selftest) => not_yet("gpu selftest", "GP6"),
        Command::Gpu(GpuCommand::Bench { .. }) => not_yet("gpu bench", "GP6"),
        Command::Export(ExportCommand::Tempestarium { .. }) => not_yet("export tempestarium", "X1"),
    }
}

fn main() {
    // Before anything touches rayon: the global pool gets one thread (plan 2.9). The evaluation
    // pool of T threads is created by the engine from `EvalOpts::threads` (`eval/threads.rs`).
    init_global_pool();
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() { EXIT_ERROR } else { EXIT_OK };
            let _ = e.print();
            std::process::exit(code);
        }
    };
    match run(cli) {
        Ok(()) => std::process::exit(EXIT_OK),
        Err(e) => {
            eprintln!("terrane: {e}");
            std::process::exit(e.exit_code());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_tree_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn every_subcommand_is_declared() {
        let c = Cli::command();
        let names: Vec<_> = c
            .get_subcommands()
            .map(|s| s.get_name().to_string())
            .collect();
        for n in [
            "eval", "info", "nodes", "plan", "build", "bench", "convert", "cache", "palette",
            "render", "gpu", "export",
        ] {
            assert!(names.iter().any(|x| x == n), "missing {n}");
        }
        let gpu = c.find_subcommand("gpu").map(|g| {
            g.get_subcommands()
                .map(|s| s.get_name().to_string())
                .collect::<Vec<_>>()
        });
        assert_eq!(
            gpu,
            Some(vec!["info".into(), "selftest".into(), "bench".into()])
        );
        assert!(
            c.find_subcommand("export")
                .and_then(|e| e.find_subcommand("tempestarium"))
                .is_some()
        );
    }

    #[test]
    fn global_flags_on_every_evaluating_command() {
        let flags = [
            "--threads",
            "--compute",
            "--gpu-adapter",
            "--gpu-mem",
            "--gpu-allow-software",
        ];
        let lines: [&[&str]; 6] = [
            &[
                "terrane",
                "eval",
                "p.terrane",
                "--node",
                "1",
                "--out",
                "o.png",
            ],
            &["terrane", "plan", "p.terrane"],
            &["terrane", "build", "p.terrane"],
            &["terrane", "bench"],
            &["terrane", "render", "p.terrane"],
            &[
                "terrane",
                "export",
                "tempestarium",
                "p.terrane",
                "--node",
                "1",
                "--out",
                "d",
            ],
        ];
        for base in lines {
            let mut v: Vec<&str> = base.to_vec();
            v.extend([
                flags[0], "4", flags[1], "gpu", flags[2], "0", flags[3], "512M", flags[4],
            ]);
            let cli = Cli::try_parse_from(&v).unwrap_or_else(|e| panic!("{v:?}: {e}"));
            let f = match cli.command {
                Command::Eval(a) => a.flags,
                Command::Plan(a) => a.flags,
                Command::Build(a) => a.flags,
                Command::Bench(a) => a.flags,
                Command::Render(a) => a.flags,
                Command::Export(ExportCommand::Tempestarium { flags, .. }) => flags,
                other => panic!("{other:?}"),
            };
            assert_eq!(
                f,
                EvalFlags {
                    threads: Some(ThreadSetting::Count(4)),
                    compute: Some(ComputePolicy::GpuPreferred),
                    gpu_adapter: Some("0".into()),
                    gpu_mem: Some(512 << 20),
                    gpu_allow_software: true,
                }
            );
        }
    }

    #[test]
    fn build_accepts_its_extra_flags() {
        let cli = Cli::try_parse_from([
            "terrane",
            "build",
            "p.terrane",
            "--low-priority",
            "--accept-driver-change",
            "--resume",
            "--progress",
            "json",
        ])
        .unwrap();
        match cli.command {
            Command::Build(b) => {
                assert!(b.low_priority && b.accept_driver_change && b.resume);
                assert_eq!(b.progress.as_deref(), Some("json"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn threads_parser() {
        assert_eq!(parse_threads("auto"), Ok(ThreadSetting::Auto));
        assert_eq!(parse_threads("3"), Ok(ThreadSetting::Count(3)));
        assert!(parse_threads("0").is_err());
        assert!(parse_threads("inherit").is_err());
        assert!(parse_threads("many").is_err());
    }

    #[test]
    fn compute_parser() {
        assert_eq!(parse_compute("cpu"), Ok(ComputePolicy::CpuOnly));
        assert_eq!(parse_compute("gpu"), Ok(ComputePolicy::GpuPreferred));
        assert_eq!(parse_compute("auto"), Ok(ComputePolicy::Auto));
        assert!(parse_compute("tpu").is_err());
    }

    #[test]
    fn size_parser() {
        assert_eq!(parse_size("1024"), Ok(1024));
        assert_eq!(parse_size("1k"), Ok(1024));
        assert_eq!(parse_size("512M"), Ok(512 << 20));
        assert_eq!(parse_size("2GiB"), Ok(2 << 30));
        assert_eq!(parse_size("3gb"), Ok(3 << 30));
        assert_eq!(parse_size("1T"), Ok(1 << 40));
        assert!(parse_size("").is_err());
        assert!(parse_size("M").is_err());
        assert!(parse_size("-1G").is_err());
        assert!(parse_size("99999999999T").is_err());
    }

    #[test]
    fn exit_codes() {
        assert_eq!(CliError::Usage("x".into()).exit_code(), EXIT_ERROR);
        assert_eq!(CliError::Failed("x".into()).exit_code(), EXIT_ERROR);
        assert_eq!(CliError::Cancelled.exit_code(), EXIT_CANCELLED);
        assert_eq!(CliError::Refused("x".into()).exit_code(), EXIT_PREFLIGHT);
        assert_eq!(
            CliError::NotYet {
                command: "build",
                owner: "B4"
            }
            .exit_code(),
            EXIT_ERROR
        );
    }

    #[test]
    fn stubs_report_their_owner() {
        for (args, owner) in [
            (vec!["terrane", "build", "p.terrane"], "B4"),
            (vec!["terrane", "gpu", "info"], "GP6"),
            (vec!["terrane", "gpu", "bench", "--out", "d"], "GP6"),
            (vec!["terrane", "palette", "extract", "img.png"], "N20"),
            (
                vec![
                    "terrane",
                    "export",
                    "tempestarium",
                    "p",
                    "--node",
                    "1",
                    "--out",
                    "d",
                ],
                "X1",
            ),
        ] {
            let cli = Cli::try_parse_from(&args).unwrap();
            match run(cli) {
                Err(CliError::NotYet { owner: o, .. }) => assert_eq!(o, owner),
                other => panic!("{args:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn cpu_setup_and_flags_setup() {
        let reg = Arc::new(Registry::new());
        let s = Setup::cpu(&reg, 0).unwrap();
        assert_eq!(s.threads, 1);
        assert_eq!(s.pool.threads(), 1);
        assert!(s.compute.is_none());
        assert_eq!(s.backend_name(), "cpu");
        assert_eq!(s.gpu_jobs_run(), 0);
        let flags = EvalFlags {
            threads: Some(ThreadSetting::Count(1)),
            compute: Some(ComputePolicy::CpuOnly),
            ..EvalFlags::default()
        };
        let s = Setup::from_flags(&flags, &reg).unwrap();
        assert_eq!(s.threads, 1);
        assert_eq!(s.pool.threads(), 1);
        assert_eq!(s.pool.prefix(), EVAL_PREFIX);
        assert!(s.compute.is_none());
        assert!(s.notes.iter().any(|n| n.contains("CPU only")));
        // a count above the cores is clamped
        let flags = EvalFlags {
            threads: Some(ThreadSetting::Count(10_000)),
            compute: Some(ComputePolicy::CpuOnly),
            ..EvalFlags::default()
        };
        let s = Setup::from_flags(&flags, &reg).unwrap();
        assert_eq!(s.threads, s.cores);
    }

    #[test]
    fn registry_and_features() {
        let reg = registry();
        // the real packs are always registered (N01 on); the trial pack only with its feature
        assert!(reg.problems().is_empty(), "{:?}", reg.problems());
        assert!(reg.get("basic.noise").is_some());
        assert_eq!(
            reg.get("trial.noise").is_some(),
            cfg!(feature = "trial-nodes")
        );
        assert_eq!(features().contains(&"gpu"), cfg!(feature = "gpu"));
    }
}
