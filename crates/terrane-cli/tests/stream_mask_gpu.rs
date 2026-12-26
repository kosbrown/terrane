//! HR8 definition of done, repeated by a test (gap fix M2.5 round 1): the stream mask of a
//! noise -> Hydraulic Erosion graph is bit-equal for `--compute cpu` and a forced GPU run
//! (`--compute gpu --gpu-allow-software`, lavapipe on a machine without a GPU). The graph is the
//! HR8 fixture (`tests/fixtures/m25/HR8.terrane`: two Noise nodes, Field Math, Hydraulic
//! Erosion); the stream mask is the erosion `flow` output, written as f32 EXR so the comparison
//! is on the stored floats, not on 16-bit PNG steps.
//!
//! In the GPU run the Noise nodes run on the GPU kernel (checked: `gpu_jobs + gpu_cache_hits > 0`,
//! as the kernel self-test can compute the request's steps); the erosion's drainage comes from
//! its `prepare`, which always runs on the CPU. Without a Vulkan adapter the test fails unless
//! `TERRANE_GPU_TESTS=skip` (as `cli::eval_gpu_software_strict`).

#![cfg(feature = "gpu")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

fn fixture() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/m25/HR8.terrane")
        .display()
        .to_string()
}

/// Evaluates the erosion `flow` output at 256 px; returns the JSON summary and the EXR path.
fn eval_flow(dir: &Path, compute: &[&str]) -> (serde_json::Value, String, PathBuf) {
    let tag = compute[0..2].join("-");
    let out = dir.join(format!("flow-{tag}.exr"));
    let o = out.display().to_string();
    let land = fixture();
    let mut args = vec![
        "eval",
        &land,
        "--node",
        "Erosion",
        "--port",
        "flow",
        "--res",
        "256",
        "--out",
        &o,
        "--threads",
        "2",
    ];
    args.extend_from_slice(compute);
    let r = std::process::Command::new(env!("CARGO_BIN_EXE_terrane"))
        .env_remove("TERRANE_THREADS")
        .env_remove("TERRANE_COMPUTE")
        .env_remove("TERRANE_GPU_STRICT")
        .args(&args)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&r.stderr).to_string();
    assert!(r.status.success(), "{compute:?}: {err}");
    let v: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    (v, err, out)
}

/// The f32 values of the single channel of a mask EXR.
fn exr_values(path: &Path) -> (usize, usize, Vec<f32>) {
    use exr::prelude::*;
    let img = read_first_flat_layer_from_file(path).unwrap();
    let size = img.layer_data.size;
    let ch = &img.layer_data.channel_data.list;
    assert_eq!(ch.len(), 1, "one channel expected");
    let vals: Vec<f32> = ch[0].sample_data.values_as_f32().collect();
    (size.width(), size.height(), vals)
}

#[test]
fn erosion_stream_mask_is_bit_equal_for_cpu_and_forced_gpu() {
    let dir = tempfile::tempdir().unwrap();
    let (vc, _, cpu) = eval_flow(dir.path(), &["--compute", "cpu"]);
    assert_eq!(vc["backend"], "cpu", "{vc}");
    assert_eq!(vc["port"], "flow", "{vc}");
    let (vg, err, gpu) = eval_flow(dir.path(), &["--compute", "gpu", "--gpu-allow-software"]);
    if !vg["backend"].as_str().unwrap_or("").starts_with("gpu/") {
        let skip = std::env::var("TERRANE_GPU_TESTS").is_ok_and(|s| s.trim() == "skip");
        assert!(
            skip,
            "no Vulkan adapter ({err}); set TERRANE_GPU_TESTS=skip to skip GPU tests"
        );
        eprintln!("skipped (TERRANE_GPU_TESTS=skip): no Vulkan adapter");
        return;
    }
    // GPU work of the request: jobs it ran, or GPU results it took from the cache. Below the
    // erosion's S the request's steps are the kernel self-test's steps (the levels run at S
    // whatever the request size), so they come from the cache: `gpu_jobs` can be 0 while the
    // noise and the erosion level were computed by their GPU kernels.
    let jobs = vg["gpu_jobs"].as_u64().unwrap_or(0);
    let hits = vg["gpu_cache_hits"].as_u64().unwrap_or(0);
    assert!(jobs + hits > 0, "the noise did not run on the GPU: {vg}");
    // A forced GPU run on the GPU backend, never a quiet CPU fallback.
    assert!(
        vg["backend"].as_str().unwrap_or("").starts_with("gpu/"),
        "{vg}"
    );
    assert!(vc["gpu_cache_hits"].as_u64() == Some(0), "{vc}");
    let (cw, chh, c) = exr_values(&cpu);
    let (gw, gh, g) = exr_values(&gpu);
    assert_eq!((cw, chh), (256, 256));
    assert_eq!((gw, gh), (cw, chh));
    assert!(c.iter().any(|&x| x > 0.0), "the stream mask is empty");
    let differ = c
        .iter()
        .zip(&g)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    assert_eq!(
        differ,
        0,
        "{differ} of {} stream mask values differ",
        c.len()
    );
}
