//! GP6: `terrane gpu info`, `selftest` and `bench` end to end through the real binary.
//!
//! Without a Vulkan driver (VK_ICD_FILENAMES pointing to nothing) on every build; on lavapipe
//! as a software adapter with the feature `gpu` (`TERRANE_GPU_TESTS=skip` skips those). Every
//! run gets its own GPU store (`TERRANE_GPU_STORE`), so the user's cache is never touched.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

/// A Vulkan loader configuration that finds no driver.
const NO_DRIVER: &str = "/nonexistent/terrane-no-icd.json";

fn bin(store: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_terrane"));
    c.env_remove("TERRANE_GPU_ADAPTER")
        .env_remove("TERRANE_GPU_ALLOW_SOFTWARE")
        .env("TERRANE_GPU_STORE", store);
    c
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn without_driver(store: &Path, args: &[&str]) -> Output {
    bin(store)
        .env("VK_ICD_FILENAMES", NO_DRIVER)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn info_without_a_driver_says_so_and_exits_0() {
    let dir = tempfile::tempdir().unwrap();
    let o = without_driver(dir.path(), &["gpu", "info"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.contains("chosen        none"), "{out}");
    let o = without_driver(dir.path(), &["gpu", "info", "--json"]);
    assert_eq!(o.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["chosen"].is_null());
    assert!(v["message"].as_str().unwrap().len() > 10, "{v}");
}

#[test]
fn bench_and_selftest_without_a_driver_exit_1_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("report");
    let bench = ["gpu", "bench", "--out", out.to_str().unwrap()];
    for args in [&bench[..], &["gpu", "selftest"][..]] {
        let o = without_driver(dir.path(), args);
        assert_eq!(o.status.code(), Some(1), "{args:?}: {}", text(&o.stdout));
        let err = text(&o.stderr);
        assert!(err.contains("no usable GPU"), "{args:?}: {err}");
    }
    assert!(!out.join("terrane-gpu-report.json").exists());
}

/// lavapipe tests: skipped with `TERRANE_GPU_TESTS=skip`.
#[cfg(feature = "gpu")]
fn gpu_tests_skipped() -> bool {
    std::env::var("TERRANE_GPU_TESTS").is_ok_and(|v| v == "skip")
}

#[cfg(feature = "gpu")]
fn on_lavapipe(store: &Path, args: &[&str]) -> Output {
    let o = bin(store)
        .args(args)
        .arg("--gpu-allow-software")
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{args:?}\nstdout: {}\nstderr: {}",
        text(&o.stdout),
        text(&o.stderr)
    );
    o
}

#[cfg(feature = "gpu")]
#[test]
fn info_and_selftest_run_on_lavapipe() {
    if gpu_tests_skipped() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v: Value =
        serde_json::from_slice(&on_lavapipe(dir.path(), &["gpu", "info", "--json"]).stdout)
            .unwrap();
    assert_eq!(v["chosen"]["caps"]["kind"], "Software", "{v}");
    assert!(v["chosen"]["budget_bytes"].as_u64().unwrap() >= 256 << 20);
    let o = on_lavapipe(dir.path(), &["gpu", "selftest", "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let kernels = v["kernels"].as_array().unwrap();
    assert!(!kernels.is_empty());
    assert!(kernels.iter().all(|k| k["outcome"] == "passed"), "{v}");
    // the results are stored, and info reads them back
    let v: Value =
        serde_json::from_slice(&on_lavapipe(dir.path(), &["gpu", "info", "--json"]).stdout)
            .unwrap();
    assert_eq!(
        v["chosen"]["store"]["selftests_passed"].as_u64(),
        Some(kernels.len() as u64)
    );
}

/// A build tested every kernel again, each one with all nodes before it: minutes for a large
/// graph, while the app showed "Building (start)".
#[cfg(feature = "gpu")]
#[test]
fn a_build_uses_the_stored_selftests() {
    if gpu_tests_skipped() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let out = dir.path().join("h.png");
    let project =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates/mountain-range.terrane");
    let eval = || {
        let args = [
            "eval",
            project.to_str().unwrap(),
            "--node",
            "2",
            "--res",
            "64",
        ];
        let o = on_lavapipe(
            &store,
            &[
                &args[..],
                &["--compute", "gpu", "--out", out.to_str().unwrap()],
            ]
            .concat(),
        );
        text(&o.stderr).matches("GPU self-test of").count()
    };
    assert!(eval() > 0, "nothing stored: the kernels are tested");
    on_lavapipe(&store, &["gpu", "selftest"]);
    assert_eq!(eval(), 0);
}

#[cfg(feature = "gpu")]
#[test]
fn quick_bench_on_lavapipe_writes_a_report_and_stores_no_mark() {
    if gpu_tests_skipped() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("report");
    let o = on_lavapipe(
        &dir.path().join("store"),
        &[
            "gpu",
            "bench",
            "--quick",
            "--out",
            &out.display().to_string(),
        ],
    );
    assert!(text(&o.stdout).starts_with("Software adapter: these numbers are not a speed"));
    let json = std::fs::read_to_string(out.join("terrane-gpu-report.json")).unwrap();
    let r: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(r["adapter"]["kind"], "Software");
    assert_eq!(r["speed_measurement"], false);
    assert!(
        json.lines()
            .nth(1)
            .unwrap()
            .contains("not a speed measurement")
    );
    let md = std::fs::read_to_string(out.join("terrane-gpu-report.md")).unwrap();
    assert!(
        md.lines()
            .next()
            .unwrap()
            .contains("not a speed measurement")
    );
    // every step produced numbers
    assert!(!r["kernels"].as_array().unwrap().is_empty(), "{r}");
    assert!(r["transfers"]["upload_mb_s"].as_f64().unwrap() > 0.0);
    assert!(r["longest_dispatch"]["ms"].as_f64().unwrap() > 0.0);
    let build = &r["tiled_build"];
    assert!(
        build["largest_difference"].as_f64().unwrap() < 1e-2,
        "{build}"
    );
    assert!(
        !build["gpu_nodes"].as_array().unwrap().is_empty(),
        "{build}"
    );
    assert!(build["gpu_jobs"].as_u64().unwrap() > 0, "{build}");
    assert_eq!(r["thread_scaling"].as_array().unwrap().len(), 3, "{r}");
    assert!(!out.join("terrane-gpu-bench-build").exists());
    // a software adapter never sets the benchmark mark or stores the calibration
    assert_eq!(r["stored"]["benchmark_mark"], false);
    for f in std::fs::read_dir(dir.path().join("store")).unwrap() {
        let rec: Value =
            serde_json::from_str(&std::fs::read_to_string(f.unwrap().path()).unwrap()).unwrap();
        assert!(
            rec["bench_report"].is_null() && rec["calibration"].is_null(),
            "{rec}"
        );
    }
}
