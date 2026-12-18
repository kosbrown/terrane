//! E1b: rule 12 on the device for the two trial GPU kernels (plan 2.10). The kernels live in the
//! pack's library module `terrane_pack_trial::gpu` (wgpu-free) and are attached with `attach_gpu`:
//!
//! - `trial.noise` (Pointwise source): the CPU builds the per-octave axis tables (lattice cell
//!   and smoothed fraction of every column and row, exactly as `noise::axis_table`), the kernel
//!   hashes the four lattice corners with the shared WGSL hash and blends them in the CPU's
//!   order of operations;
//! - `trial.blur` (Halo, maskable): the padded input is uploaded, a first dispatch makes the
//!   horizontal sums over the grown rows, a second the vertical sums times `inv_count`.
//!
//! Both run through every rule-12 check on the shared device (lavapipe here): CPU parity, GPU
//! tiled against GPU whole, second run, far corner, cancel, painted mask chain, injected faults
//! (forced fallback to the CPU) and a fault at tile 5 of 16. Built only with the feature
//! `gpu-tests` so the pack stays wgpu-free; run (one process, one device):
//!
//! `tools/agent-env.sh E1b gpu -- cargo test -p terrane-pack-trial --features gpu-tests --test gpu_kernels -- --test-threads=1 --nocapture`

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::gpu::types::GpuKernel;
use terrane_core::node::Node;
use terrane_pack_trial::blur::TrialBlur;
use terrane_pack_trial::gpu::{BLUR_KERNEL, NOISE_KERNEL, attach_gpu};
use terrane_pack_trial::noise::TrialNoise;
use terrane_testkit::cfg::Tier;
use terrane_testkit_gpu::parity::{
    Check, GpuChecker, KERNELS_ENV, check_gpu_kernels, selected_kernels,
};
use terrane_testkit_gpu::runner;

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

/// Every check of rule 12 for both kernels, through the pack runner (the trial pack's
/// `register` and `attach_gpu`), tier from `TERRANE_TIER`.
#[test]
fn both_trial_kernels_pass_rule_12() {
    let tier = Tier::from_env();
    let report = check_gpu_kernels(terrane_pack_trial::register, attach_gpu, tier);
    println!("{}", report.summary());
    if let Some(why) = &report.skipped {
        println!("skipped: {why}");
        return;
    }
    assert!(report.is_ok(), "{}", report.summary());
    let checked: Vec<&str> = report.kernels.iter().map(|k| k.type_id.as_str()).collect();
    // Quick tier: CI names the changed kernels in TERRANE_GPU_KERNELS (unset = all).
    let wanted = match tier {
        Tier::Quick => selected_kernels(std::env::var(KERNELS_ENV).ok().as_deref()),
        Tier::Full => None,
    };
    for t in ["trial.noise", "trial.blur"] {
        let expected = wanted.as_ref().is_none_or(|w| w.contains(t));
        assert_eq!(checked.contains(&t), expected, "{t}: {checked:?}");
    }
    for k in &report.kernels {
        for c in Check::ALL {
            assert!(k.passed(c), "{} {c:?}:\n{}", k.type_id, k.summary());
        }
    }
}

/// The tiled request and the forced fallback once more, one kernel at a time, so a failure names
/// the kernel and the check.
#[test]
fn tiled_and_forced_fallback_per_kernel() {
    if runner::device().is_none() {
        return;
    }
    let checks = [Check::TiledWhole, Check::Faults, Check::TiledFault];
    for (node, kernel) in [
        (
            Arc::new(TrialNoise) as Arc<dyn Node>,
            &NOISE_KERNEL as &'static dyn GpuKernel,
        ),
        (Arc::new(TrialBlur), &BLUR_KERNEL),
    ] {
        let r = GpuChecker::new(node, kernel).only(&checks).run();
        println!("{}", r.summary());
        for c in checks {
            assert!(r.passed(c), "{c:?}:\n{}", r.summary());
        }
    }
}
