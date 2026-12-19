//! `terrane-app`: the desktop app (plan 2.8). Owner A0. Module list by E0a.
//!
//! Parses the command line, resolves the thread plan (`--threads`, `TERRANE_THREADS`, Auto =
//! cores - 1), then runs the shell in the eframe window or, with `--offscreen`, in the kittest
//! host. Log lines go to stderr.

mod cli;
mod eframe_host;
mod gpu;
mod kittest_host;
mod panels;
mod record;
mod render_bridge;

use std::process::ExitCode;

use clap::Parser;
use terrane_app_core::ctx::{HostInfo, HostKind, policy_name};
use terrane_core::eval::threads::{Role, ThreadPlan, ThreadRequest};
use terrane_core::gpu::types::ComputePolicy;

use crate::cli::Args;

/// The thread plan of the app (Role::AppPreview).
fn thread_plan(args: &Args) -> Result<ThreadPlan, String> {
    let mut req = ThreadRequest::from_process(Role::AppPreview);
    req.cli = args.threads;
    ThreadPlan::for_this_machine(&req).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    // Before anything touches rayon (plan 2.9, docs/dev/threads.md): the global pool gets one
    // thread named `terrane-global`. Without it a stray `ops::par` call (the viewport's default
    // sky light in `terrane-view`) started an unnamed global pool of C threads.
    terrane_core::eval::threads::init_global_pool();
    let args = Args::parse();
    for f in args.not_available() {
        eprintln!("terrane-app: {f}: not available yet; ignored");
    }
    let plan = match thread_plan(&args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("terrane-app: {e}");
            return ExitCode::from(2);
        }
    };
    let compute = args.compute.unwrap_or(ComputePolicy::Auto);
    eprintln!(
        "terrane-app: threads {} of {} cores ({:?}); compute {}",
        plan.threads,
        plan.cores,
        plan.source,
        policy_name(compute)
    );
    let host = HostInfo {
        kind: if args.offscreen {
            HostKind::Kittest
        } else {
            HostKind::Window
        },
        accesskit: args.dump_ui.is_some() || args.script.is_some(),
        threads: plan.threads,
        compute,
        no_animations: args.no_animations,
    };
    let code = if args.offscreen {
        // The kittest device prefers software adapters; compute keeps its own ranking.
        let open = gpu::open_compute(&gpu::ComputeRequest {
            adapter: args.gpu_adapter.clone(),
            allow_software: args.gpu_allow_software,
            window_adapter: None,
            eval_pool: None,
        });
        for n in &open.notes {
            eprintln!("terrane-app: {n}");
        }
        kittest_host::run(&args, host, open.handles)
    } else {
        let mut notes = Vec::new();
        let code = eframe_host::run(args, host, &mut notes);
        for n in &notes {
            eprintln!("terrane-app: {n}");
        }
        code
    };
    ExitCode::from(code.clamp(0, 255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_plan_honours_the_flag() {
        let a = Args::parse_from(["terrane-app", "--threads", "1"]);
        let p = thread_plan(&a).unwrap();
        assert_eq!(p.threads, 1);
        assert_eq!(p.role, Role::AppPreview);
        let p = thread_plan(&Args::parse_from(["terrane-app", "--threads", "auto"])).unwrap();
        assert!(p.threads >= 1 && p.threads <= p.cores);
    }
}
