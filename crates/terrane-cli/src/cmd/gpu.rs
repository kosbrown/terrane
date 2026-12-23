//! `terrane gpu info | selftest | bench` (plan 2.10, plan 5 "CLI"). Owner: GP6.
//!
//! - `info`: the Vulkan adapters of this machine, the one Auto (or `--gpu-adapter`) chooses,
//!   its limits, memory heaps, features and GPU memory budget, and what the GPU store holds for
//!   it (self-tests, calibration, benchmark mark). Opens no device. Without an adapter it says
//!   so and exits 0.
//! - `selftest`: probes every attached kernel against its CPU node (GP2's self-test, fresh, not
//!   read from the store) and stores the results for the app and builds. Exit 1 without a usable
//!   adapter.
//! - `bench`: the user's GPU benchmark ([`bench`]): self-test, calibration, ns per pixel of
//!   every kernel on both backends at 1K, 2K and 4K, transfer rates, the longest single
//!   dispatch, one small tiled build on both backends, thread scaling of three CPU kernels.
//!   Writes `terrane-gpu-report.json` and `.md` ([`report`]) and stores the calibration and the
//!   benchmark mark that "Auto after benchmark" reads, but never for a software adapter: its
//!   numbers are not a speed measurement. Exit 1 without a usable adapter.
//!
//! The GPU code needs the cargo feature `gpu`; without it `info` says so (exit 0) and the other
//! two exit 1.

use crate::{CliError, emit, parse_size};
use clap::{Args, Subcommand};
use std::path::PathBuf;

#[cfg(feature = "gpu")]
mod bench;
#[cfg(feature = "gpu")]
mod info;
#[cfg(feature = "gpu")]
mod open;
#[cfg(feature = "gpu")]
mod report;
#[cfg(feature = "gpu")]
mod selftest;

/// `terrane gpu ...`.
#[derive(Subcommand, Debug)]
pub enum GpuCommand {
    /// Adapters, the chosen adapter, limits, heaps, features, budget and stored state.
    Info(InfoArgs),
    /// Test every GPU kernel against its CPU node and store the results.
    Selftest(SelftestArgs),
    /// Measure the GPU against the CPU, write a report and store the calibration.
    Bench(BenchArgs),
}

/// How the adapter is chosen (the GPU flags of the evaluating commands).
#[derive(Args, Debug, Clone, Default, PartialEq)]
pub struct AdapterFlags {
    /// GPU adapter by name (substring) or index. Default: `TERRANE_GPU_ADAPTER`, else Auto.
    #[arg(long, value_name = "NAME|INDEX")]
    pub gpu_adapter: Option<String>,
    /// GPU memory budget, for example `512M` or `2G` (256 MiB ... 16 GiB). Default: auto.
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    pub gpu_mem: Option<u64>,
    /// Allow a software adapter such as lavapipe (tests only: not a speed measurement). Also
    /// `TERRANE_GPU_ALLOW_SOFTWARE=1`.
    #[arg(long)]
    pub gpu_allow_software: bool,
}

/// `terrane gpu info`.
#[derive(Args, Debug)]
pub struct InfoArgs {
    #[command(flatten)]
    pub flags: AdapterFlags,
    /// One JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}

/// `terrane gpu selftest`.
#[derive(Args, Debug)]
pub struct SelftestArgs {
    #[command(flatten)]
    pub flags: AdapterFlags,
    /// One JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}

/// `terrane gpu bench`.
#[derive(Args, Debug)]
#[command(
    long_about = "Measure this machine's GPU against its CPU: self-test, calibration, \
    ns per pixel of every GPU kernel at 1K, 2K and 4K, upload and readback rates, the longest \
    single dispatch, one small tiled build on both backends and thread scaling of three CPU \
    kernels. Writes terrane-gpu-report.json and terrane-gpu-report.md into --out and stores the \
    calibration and the benchmark mark for this adapter and driver (not for a software adapter)."
)]
pub struct BenchArgs {
    #[command(flatten)]
    pub flags: AdapterFlags,
    /// Folder for the report files (created if missing).
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub out: PathBuf,
    /// A short run: 1K only, one timed run each, a smaller build (a smoke test, not for sending).
    #[arg(long)]
    pub quick: bool,
}

/// Runs `terrane gpu ...`.
pub fn main(c: &GpuCommand) -> Result<(), CliError> {
    match c {
        GpuCommand::Info(a) => run_info(a),
        GpuCommand::Selftest(a) => run_selftest(a),
        GpuCommand::Bench(a) => run_bench(a),
    }
}

#[cfg(feature = "gpu")]
fn run_info(a: &InfoArgs) -> Result<(), CliError> {
    emit(&info::run(a))
}

#[cfg(feature = "gpu")]
fn run_selftest(a: &SelftestArgs) -> Result<(), CliError> {
    emit(&selftest::run(a)?)
}

#[cfg(feature = "gpu")]
fn run_bench(a: &BenchArgs) -> Result<(), CliError> {
    emit(&bench::run(a)?)
}

/// The sentence every command prints when this binary has no GPU support.
#[cfg(not(feature = "gpu"))]
const NO_GPU_FEATURE: &str =
    "this terrane binary was built without GPU support (cargo feature `gpu`)";

#[cfg(not(feature = "gpu"))]
fn run_info(a: &InfoArgs) -> Result<(), CliError> {
    if a.json {
        let v = serde_json::json!({
            "adapters": [],
            "chosen": null,
            "message": format!("No usable GPU: {NO_GPU_FEATURE}."),
        });
        emit(&format!("{v}\n"))
    } else {
        emit(&format!(
            "adapters      0\nchosen        none\nNo usable GPU: {NO_GPU_FEATURE}.\n"
        ))
    }
}

#[cfg(not(feature = "gpu"))]
fn run_selftest(_: &SelftestArgs) -> Result<(), CliError> {
    Err(CliError::Failed(format!("no usable GPU: {NO_GPU_FEATURE}")))
}

#[cfg(not(feature = "gpu"))]
fn run_bench(_: &BenchArgs) -> Result<(), CliError> {
    Err(CliError::Failed(format!("no usable GPU: {NO_GPU_FEATURE}")))
}
