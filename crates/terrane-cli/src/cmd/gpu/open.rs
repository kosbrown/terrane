//! Opening the GPU for `terrane gpu selftest` and `bench`: the adapter choice from the flags
//! and the environment, the executor with every attached kernel, the GPU store, and the
//! self-test results written back to the store.

use super::AdapterFlags;
use crate::CliError;
use std::sync::Arc;
use terrane_core::eval::threads::EvalPool;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::GpuExecutor;
use terrane_core::registry::Registry;
use terrane_gpu::adapter::{AdapterChoice, AdapterSelector};
use terrane_gpu::executor::{ExecutorOptions, WgpuExecutor, clamp_budget};
use terrane_gpu::selftest::{Outcome, SelfTestReport};
use terrane_gpu::store::GpuStore;

/// An opened GPU: the executor, its kernels and the store of this user.
pub struct OpenedGpu {
    pub exec: Arc<WgpuExecutor>,
    pub kernels: Arc<GpuRegistry>,
    pub store: Option<GpuStore>,
}

impl OpenedGpu {
    /// The executor as the engine and GP2's functions take it.
    pub fn dyn_exec(&self) -> Arc<dyn GpuExecutor> {
        self.exec.clone()
    }
}

/// The adapter choice: `TERRANE_GPU_ADAPTER` / `TERRANE_GPU_ALLOW_SOFTWARE`, overridden by the
/// flags.
pub fn adapter_choice(flags: &AdapterFlags) -> Result<AdapterChoice, CliError> {
    let mut choice = AdapterChoice::from_env();
    if let Some(a) = &flags.gpu_adapter {
        let sel = AdapterSelector::parse(a)
            .ok_or_else(|| CliError::Usage("--gpu-adapter: give a name or an index".into()))?;
        choice = choice.with_selector(sel);
    }
    if flags.gpu_allow_software {
        choice.allow_software = true;
    }
    Ok(choice)
}

/// Opens the executor with every kernel of `terrane-gpu-kernels` attached (kernels whose node
/// is missing or stale are refused by the registry). `eval_pool` runs the kernels' CPU parts.
/// Error: a sentence that says why no GPU could be used, for exit code 1.
pub fn open_gpu(
    flags: &AdapterFlags,
    nodes: &Registry,
    eval_pool: Option<Arc<EvalPool>>,
) -> Result<OpenedGpu, CliError> {
    let opts = ExecutorOptions {
        choice: adapter_choice(flags)?,
        budget: flags.gpu_mem.map(clamp_budget),
        eval_pool,
        ..ExecutorOptions::default()
    };
    let exec = WgpuExecutor::open(opts).map_err(|e| {
        CliError::Failed(format!(
            "no usable GPU: {e}. Run `terrane gpu info` to see the adapters; a software adapter \
             needs --gpu-allow-software and is not a speed measurement"
        ))
    })?;
    let mut kernels = GpuRegistry::for_nodes(nodes);
    terrane_gpu_kernels::attach(&mut kernels);
    for p in kernels.problems() {
        eprintln!("terrane: kernel not attached: {p}");
    }
    Ok(OpenedGpu {
        exec: Arc::new(exec),
        kernels: Arc::new(kernels),
        store: GpuStore::from_env(),
    })
}

/// Runs the self-test of every kernel now (results in the store are not reused), gives the
/// results to the executor and stores the passed and failed ones. A store error is a note on
/// stderr, never a failure of the command.
pub fn fresh_selftest(gpu: &OpenedGpu, nodes: &Registry) -> SelfTestReport {
    let report = terrane_gpu::selftest::run(&gpu.dyn_exec(), nodes, &gpu.kernels, None);
    report.apply(&gpu.exec);
    if let Some(store) = &gpu.store {
        let saved = store.update(&report.key, |rec| {
            for r in report
                .results
                .iter()
                .filter(|r| r.outcome != Outcome::NotTested)
            {
                rec.set_selftest(&r.type_id, r.kernel_version, r.record.clone());
            }
        });
        if let Err(e) = saved {
            eprintln!("terrane: the self-test results were not stored: {e}");
        }
    }
    report
}

/// GP1b's heap line without its `heaps: ` prefix.
pub fn heaps_text(describe: &str) -> String {
    describe
        .strip_prefix("heaps: ")
        .unwrap_or(describe)
        .to_string()
}

/// The word for a self-test outcome in reports.
pub fn outcome_word(o: Outcome) -> &'static str {
    match o {
        Outcome::Passed => "passed",
        Outcome::Failed => "failed",
        Outcome::NotTested => "not tested",
    }
}
