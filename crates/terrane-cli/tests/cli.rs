//! E9: the `terrane` binary end to end (needs the feature `trial-nodes`, which registers the
//! trial and fixture nodes the fixture documents use).

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_terrane"));
    c.env_remove("TERRANE_THREADS")
        .env_remove("TERRANE_COMPUTE")
        .env_remove("TERRANE_GPU_STRICT");
    c
}

fn run(args: &[&str]) -> Output {
    bin().args(args).output().unwrap()
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
        .display()
        .to_string()
}

fn golden(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

fn eval_png(dir: &Path, name: &str, extra: &[&str]) -> (Output, Vec<u8>) {
    eval_any_png(dir, "Stack", name, extra)
}

#[cfg(feature = "gpu")]
fn eval_node_png(dir: &Path, node: &str, extra: &[&str]) -> (Output, Vec<u8>) {
    eval_any_png(dir, node, &format!("{node}-cpu.png"), extra)
}

fn eval_any_png(dir: &Path, node: &str, name: &str, extra: &[&str]) -> (Output, Vec<u8>) {
    let out = dir.join(name);
    let o = out.display().to_string();
    let land = fixture("trial-landscape.terrane");
    let mut args = vec!["eval", &land, "--node", node, "--res", "256", "--out", &o];
    args.extend_from_slice(extra);
    let r = run(&args);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let bytes = std::fs::read(&out).unwrap();
    (r, bytes)
}

#[test]
fn nodes_prints_json() {
    let r = run(&["nodes"]);
    assert!(r.status.success());
    let v: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(v["count"], 32);
}

#[test]
fn eval_writes_the_golden_png_for_one_and_four_threads() {
    let dir = tempfile::tempdir().unwrap();
    let (r, one) = eval_png(
        dir.path(),
        "t1.png",
        &["--threads", "1", "--compute", "cpu"],
    );
    let (_, four) = eval_png(
        dir.path(),
        "t4.png",
        &["--threads", "4", "--compute", "cpu"],
    );
    assert_eq!(one, four);
    assert_eq!(
        one,
        std::fs::read(golden("eval-landscape-stack-256.png")).unwrap()
    );
    assert_eq!(
        std::fs::read(dir.path().join("t1.hillshade.png")).unwrap(),
        std::fs::read(golden("eval-landscape-stack-256.hillshade.png")).unwrap()
    );
    let v: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(v["threads"], 1);
    assert_eq!(v["backend"], "cpu");
    assert_eq!(v["gpu_jobs"], 0);
}

/// Decodes a 16-bit grey PNG to values in 0..1.
fn png_values(bytes: &[u8]) -> (u32, u32, Vec<f32>) {
    let img = terrane_core::io::image_in::decode_png(bytes).unwrap();
    assert_eq!(img.channels, 1);
    (img.w, img.h, img.data)
}

/// `--compute gpu --gpu-allow-software` in strict mode: the trial kernels (`trial.noise`,
/// `trial.blur`) run on the GPU (lavapipe here) and every PNG stays within the kernel tolerance
/// (plus one 16-bit step) of the CPU golden. Without a Vulkan adapter this fails, unless
/// `TERRANE_GPU_TESTS=skip`. Needs the feature `gpu` (without it the CLI has no GPU backend).
#[cfg(feature = "gpu")]
#[test]
fn eval_gpu_software_strict() {
    use terrane_core::gpu::types::GpuTol;
    let png_tol = GpuTol {
        max_abs: GpuTol::SMOOTH.max_abs + 1.0 / 65535.0,
        rms: GpuTol::SMOOTH.rms + 1.0 / 65535.0,
        outlier_fraction: 0.0,
    };
    let dir = tempfile::tempdir().unwrap();
    let land = fixture("trial-landscape.terrane");
    for (node, has_kernel) in [("Noise", true), ("Blur", true), ("Stack", false)] {
        let out = dir
            .path()
            .join(format!("{node}-gpu.png"))
            .display()
            .to_string();
        let r = bin()
            .env("TERRANE_GPU_STRICT", "1")
            .args([
                "eval",
                &land,
                "--node",
                node,
                "--res",
                "256",
                "--out",
                &out,
                "--compute",
                "gpu",
                "--gpu-allow-software",
                "--threads",
                "2",
            ])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(r.status.success(), "{node}: {err}");
        assert!(err.contains("compute:"), "{err}");
        let v: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
        if !v["backend"].as_str().unwrap_or("").starts_with("gpu/") {
            let skip = std::env::var("TERRANE_GPU_TESTS").is_ok_and(|s| s.trim() == "skip");
            assert!(
                skip,
                "no Vulkan adapter ({err}); set TERRANE_GPU_TESTS=skip to skip GPU tests"
            );
            eprintln!("skipped (TERRANE_GPU_TESTS=skip): no Vulkan adapter");
            return;
        }
        assert!(!err.contains("kernel not attached"), "{err}");
        let jobs = v["gpu_jobs"].as_u64().unwrap_or(0);
        if has_kernel {
            assert!(jobs > 0, "{node}: no GPU job ran: {v}");
        }
        // the CPU golden: the checked-in file for Stack, a CPU run of the same binary otherwise
        let cpu = if node == "Stack" {
            std::fs::read(golden("eval-landscape-stack-256.png")).unwrap()
        } else {
            let (_, bytes) = eval_node_png(dir.path(), node, &["--compute", "cpu"]);
            bytes
        };
        let (gw, gh, g) = png_values(&std::fs::read(&out).unwrap());
        let (cw, ch, c) = png_values(&cpu);
        assert_eq!((gw, gh), (cw, ch), "{node}");
        let rep = png_tol.compare(&c, &g, 1.0);
        assert!(rep.pass, "{node}: {rep:?}");
    }
}

#[test]
fn eval_runs_an_action() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().display().to_string();
    let land = fixture("trial-landscape.terrane");
    let r = run(&["eval", &land, "--action", "Actions:measure", "--out", &d]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let v: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(v["result"]["kind"], "ParamEdits");
    assert_eq!(v["result"]["edits"][0]["param"], "level");
}

/// The thread names `TERRANE_THREAD_REPORT=1` prints after an evaluation.
fn reported_threads(stderr: &str) -> Vec<String> {
    let line = stderr
        .lines()
        .find_map(|l| l.strip_prefix("terrane: thread names: "))
        .unwrap_or_else(|| panic!("no thread report: {stderr}"));
    line.split(',').map(str::to_string).collect()
}

/// Counts the threads of the named sets of plan 2.9 and checks every `terrane-*` name is one of
/// them: the global pool (1), `terrane-eval-N` (N < T), `terrane-io-0/1` and one GPU lane.
/// Returns (eval, io, gpu, other): `other` holds the rest, the main thread (`terrane`, the
/// process name) included; threads a library starts without a name also show the process name,
/// and Mesa names its threads `terrane:<what>`.
fn check_thread_names(names: &[String], t: usize) -> (usize, usize, usize, Vec<String>) {
    let (mut eval, mut io, mut gpu, mut other) = (0, 0, 0, Vec::new());
    for n in names {
        if let Some(i) = n.strip_prefix("terrane-eval-") {
            let i: usize = i.parse().unwrap_or_else(|_| panic!("bad thread name {n}"));
            assert!(i < t, "{n}: more than {t} evaluation threads: {names:?}");
            eval += 1;
        } else if n == "terrane-io-0" || n == "terrane-io-1" {
            io += 1;
        } else if n == "terrane-gpu" {
            gpu += 1;
        } else if n == "terrane-global" {
        } else {
            assert!(
                !n.starts_with("terrane-"),
                "unknown Terrane thread {n}: {names:?}"
            );
            other.push(n.clone());
        }
    }
    assert!(eval <= t, "{names:?}");
    assert!(io <= 2, "{names:?}");
    assert!(gpu <= 1, "{names:?}");
    (eval, io, gpu, other)
}

/// Plan 2.9: `terrane eval` runs in one evaluation pool of T threads and writes through the IO
/// threads; no other thread exists on the CPU path (the files stay the golden ones).
#[test]
fn eval_uses_only_the_named_threads() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("stack.png").display().to_string();
    let land = fixture("trial-landscape.terrane");
    let r = bin()
        .env("TERRANE_THREAD_REPORT", "1")
        .args([
            "eval",
            &land,
            "--node",
            "Stack",
            "--res",
            "256",
            "--out",
            &out,
            "--threads",
            "2",
            "--compute",
            "cpu",
        ])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(r.status.success(), "{err}");
    let names = reported_threads(&err);
    let (eval, io, gpu, other) = check_thread_names(&names, 2);
    assert_eq!((eval, io, gpu), (2, 2, 0), "{names:?}");
    assert_eq!(
        other,
        ["terrane"],
        "threads outside the named sets (main is `terrane`)"
    );
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(golden("eval-landscape-stack-256.png")).unwrap()
    );
    assert_eq!(
        std::fs::read(dir.path().join("stack.hillshade.png")).unwrap(),
        std::fs::read(golden("eval-landscape-stack-256.hillshade.png")).unwrap()
    );
}

/// The GPU path: the self-test and the request (several evaluations) share one pool of T
/// threads and one GPU lane. Threads of the Vulkan driver (lavapipe) are allowed and listed.
#[cfg(feature = "gpu")]
#[test]
fn gpu_eval_keeps_one_pool_and_one_lane() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("blur.png").display().to_string();
    let land = fixture("trial-landscape.terrane");
    let r = bin()
        .env("TERRANE_THREAD_REPORT", "1")
        .env("TERRANE_GPU_STRICT", "1")
        .args([
            "eval",
            &land,
            "--node",
            "Blur",
            "--res",
            "256",
            "--out",
            &out,
            "--compute",
            "gpu",
            "--gpu-allow-software",
            "--threads",
            "2",
        ])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(r.status.success(), "{err}");
    let v: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    if !v["backend"].as_str().unwrap_or("").starts_with("gpu/") {
        let skip = std::env::var("TERRANE_GPU_TESTS").is_ok_and(|s| s.trim() == "skip");
        assert!(
            skip,
            "no Vulkan adapter ({err}); set TERRANE_GPU_TESTS=skip"
        );
        return;
    }
    assert!(v["gpu_jobs"].as_u64().unwrap_or(0) > 0, "{v}");
    let names = reported_threads(&err);
    let (eval, io, gpu, other) = check_thread_names(&names, 2);
    assert_eq!((eval, io, gpu), (2, 2, 1), "{names:?}");
    eprintln!("driver threads: {other:?}");
}

#[test]
fn info_and_exit_codes() {
    let r = run(&["info", &fixture("trial-landscape.terrane"), "--json"]);
    assert!(r.status.success());
    let v: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(v["unknown_types"], 0);
    // usage errors exit 1 (2 means cancelled)
    assert_eq!(run(&["eval"]).status.code(), Some(1));
    assert_eq!(run(&["no-such-command"]).status.code(), Some(1));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
    // stubs exit 1 and name their package
    let r = run(&["gpu", "info"]);
    assert_eq!(r.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&r.stderr).contains("GP6"));
    // bad input file
    let r = run(&[
        "eval",
        "/nonexistent.terrane",
        "--node",
        "1",
        "--out",
        "/tmp/x.png",
    ]);
    assert_eq!(r.status.code(), Some(1));
}

/// M0 verification (io): bad input files and a failing stdout are clear errors with exit code 1,
/// never a panic (exit 101).
#[test]
fn bad_inputs_and_stdout_errors_exit_1() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("o.png").display().to_string();
    let land = std::fs::read_to_string(fixture("trial-landscape.terrane")).unwrap();
    // A truncated project, a binary file, a missing file.
    let cut = dir.path().join("cut.terrane");
    std::fs::write(&cut, &land[..land.len() / 3]).unwrap();
    let bin_file = dir.path().join("bin.terrane");
    std::fs::write(&bin_file, [0xff, 0xfe, 0, 1, 2]).unwrap();
    let missing = dir.path().join("missing.terrane");
    // A world rectangle that would overflow node arithmetic.
    let mut v: serde_json::Value = serde_json::from_str(&land).unwrap();
    v["world"]["rect"] = serde_json::json!({"min": [0.0, 0.0], "max": [1e308, 1e308]});
    let huge = dir.path().join("huge.terrane");
    std::fs::write(&huge, serde_json::to_vec(&v).unwrap()).unwrap();
    for p in [&cut, &bin_file, &missing, &huge] {
        let ps = p.display().to_string();
        for args in [
            vec!["info", &ps],
            vec![
                "eval",
                &ps,
                "--node",
                "Stack",
                "--res",
                "16",
                "--out",
                &out,
                "--compute",
                "cpu",
            ],
        ] {
            let r = run(&args);
            let err = String::from_utf8_lossy(&r.stderr);
            assert_eq!(r.status.code(), Some(1), "{args:?}: {err}");
            assert!(!err.contains("panicked"), "{args:?}: {err}");
        }
    }
    let r = run(&["info", &huge.display().to_string()]);
    assert!(String::from_utf8_lossy(&r.stderr).contains("world"));
    // stdout on a full disk.
    if let Ok(full) = std::fs::OpenOptions::new().write(true).open("/dev/full") {
        let r = bin().arg("nodes").stdout(full).output().unwrap();
        let err = String::from_utf8_lossy(&r.stderr);
        assert_eq!(r.status.code(), Some(1), "{err}");
        assert!(err.contains("stdout"), "{err}");
    }
}
