//! B4: `terrane build`, `plan`, `bench`, `convert` and `cache` end to end through the real
//! binary (the style of `tests/cli.rs`). The projects are the example fixtures of
//! `tests/fixtures/m2`: N01 has an Output node; the alpine, canyon and dunes chains get one added
//! by [`with_output`]. Builds run at 64-256 px so the file stays quick.
//!
//! Exit codes (plan 5) tested here: 0 done, 1 error, 2 cancelled (SIGINT), 3 preflight refused.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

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

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/m2")
        .join(name)
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn ok(o: &Output) {
    assert!(
        o.status.success(),
        "exit {:?}: {}",
        o.status.code(),
        stderr(o)
    );
}

/// Every stdout line as JSON (panics on a line that does not parse).
fn json_lines(o: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l:?}: {e}")))
        .collect()
}

fn stdout_json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", stderr(o)))
}

/// A copy of an example chain with a 16-bit PNG height Output node reading `label`'s height.
fn with_output(dir: &Path, chain: &str, label: &str) -> PathBuf {
    let text = std::fs::read_to_string(fixture(&format!("chain-{chain}.terrane"))).unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    let g = &mut v["graph"];
    let from = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["label"] == label)
        .unwrap()["id"]
        .clone();
    let id = g["next_id"].as_u64().unwrap();
    g["next_id"] = json!(id + 1);
    g["nodes"].as_array_mut().unwrap().push(json!({
        "bypass": false, "id": id, "label": "Output", "override_res": null, "pos": [0.0, 0.0],
        "type": "basic.output",
        "params": {
            "depth": {"t": "Enum", "v": "u16"}, "format": {"t": "Enum", "v": "png"},
            "layout": {"t": "Enum", "v": "single"}, "name": {"t": "Text", "v": chain},
            "port": {"t": "Enum", "v": "height"}
        }
    }));
    g["edges"].as_array_mut().unwrap().push(json!({
        "from": {"node": from, "port": "height"}, "slot": 0,
        "to": {"node": id, "port": "height"}
    }));
    let p = dir.join(format!("{chain}.terrane"));
    std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    p
}

/// The small-build arguments: `res` px, tiles of `tile`, context 64, CPU, 2 threads.
fn small<'a>(res: &'a str, tile: &'a str) -> Vec<&'a str> {
    vec![
        "--res",
        res,
        "--tile",
        tile,
        "--context-res",
        "64",
        "--compute",
        "cpu",
        "--threads",
        "2",
    ]
}

fn build(project: &Path, out: &Path, extra: &[&str]) -> Output {
    let (p, o) = (s(project), s(out));
    let mut args = vec!["build", &p, "--out", &o];
    args.extend_from_slice(extra);
    run(&args)
}

#[test]
fn every_command_has_help() {
    for (cmd, want) in [
        (
            vec!["build", "--help"],
            "Exit codes: 0 done, 1 error, 2 cancelled, 3 preflight",
        ),
        (vec!["plan", "--help"], "seconds = CPU ns/px"),
        (vec!["bench", "--help"], "ns per pixel"),
        (vec!["convert", "--help"], "tile set"),
        (vec!["cache", "--help"], "scratch folders"),
        (vec!["cache", "info", "--help"], "Build output folders"),
        (vec!["cache", "clear", "--help"], "--gpu"),
    ] {
        let o = run(&cmd);
        ok(&o);
        let text = String::from_utf8_lossy(&o.stdout);
        assert!(text.contains(want), "{cmd:?}: no {want:?} in\n{text}");
    }
    let o = run(&["build", "--help"]);
    let text = String::from_utf8_lossy(&o.stdout);
    for flag in [
        "--profile",
        "--profile-json",
        "--resume",
        "--force",
        "--progress",
        "--mem-budget",
        "--threads",
        "--compute",
        "--gpu-adapter",
        "--gpu-mem",
        "--gpu-allow-software",
        "--low-priority",
        "--accept-driver-change",
    ] {
        assert!(text.contains(flag), "build --help lacks {flag}");
    }
}

#[test]
fn example_n01_builds_with_json_progress() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let mut extra = small("128", "64");
    extra.extend(["--progress", "json", "--low-priority", "--gpu-mem", "512M"]);
    let o = build(&fixture("N01.terrane"), &out, &extra);
    ok(&o);
    let lines = json_lines(&o);
    let events: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
    assert_eq!(events.first(), Some(&"phase"));
    assert!(events.contains(&"start"), "{events:?}");
    let start = lines.iter().find(|l| l["event"] == "start").unwrap();
    // what it expects, for the report of the build
    for key in ["memory_needed", "memory_peak", "disk_needed", "workers"] {
        assert!(start[key].as_u64().is_some_and(|n| n > 0), "{key}: {start}");
    }
    assert_eq!(start["tiles"], 4);
    assert_eq!(start["threads"], 2);
    let tiles: Vec<&Value> = lines.iter().filter(|l| l["event"] == "tile").collect();
    assert!(!tiles.is_empty());
    let last_tile = tiles.last().unwrap();
    assert_eq!(last_tile["done"], last_tile["total"]);
    let done = lines.last().unwrap();
    assert_eq!(done["event"], "done");
    assert_eq!(done["outcome"], "complete");
    assert_eq!(done["backend"], "cpu");
    assert!(out.join("manifest.json").is_file());
    for f in done["files"].as_array().unwrap() {
        assert!(out.join(f.as_str().unwrap()).is_file(), "{f}");
    }
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["complete"], true);
}

#[test]
fn example_chains_build_and_threads_do_not_change_the_files() {
    let dir = tempfile::tempdir().unwrap();
    for (chain, end) in [
        ("alpine", "Snow Cover"),
        ("canyon", "Gully Carve"),
        ("dunes", "Wind Sand"),
    ] {
        let p = with_output(dir.path(), chain, end);
        let out = dir.path().join(format!("{chain}-out"));
        let o = build(&p, &out, &small("64", "32"));
        ok(&o);
        let v = stdout_json(&o);
        assert_eq!(v["outcome"], "complete", "{chain}");
        assert_eq!(v["tiles_total"], 4, "{chain}");
        let png = out.join(format!("{chain}.png"));
        assert!(png.is_file(), "{chain}: {v}");
        if chain == "alpine" {
            let out1 = dir.path().join("alpine-1");
            let mut one = small("64", "32");
            one[9] = "1";
            let o1 = build(&p, &out1, &one);
            ok(&o1);
            assert_eq!(stdout_json(&o1)["threads"], 1);
            assert_eq!(
                std::fs::read(&png).unwrap(),
                std::fs::read(out1.join("alpine.png")).unwrap()
            );
        }
    }
}

#[test]
fn errors_exit_1() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("o");
    // a missing project, a project without Output nodes, a bad profile, an unknown profile
    for (project, extra, want) in [
        (
            dir.path().join("missing.terrane"),
            vec![],
            "missing.terrane",
        ),
        (fixture("N02.terrane"), small("64", "32"), "Output"),
        (fixture("N01.terrane"), vec!["--res", "3"], "Resolution 3"),
        (
            fixture("N01.terrane"),
            vec!["--profile", "Nope"],
            "no build profile",
        ),
    ] {
        let o = build(&project, &out, &extra);
        assert_eq!(o.status.code(), Some(1), "{project:?} {extra:?}");
        assert!(stderr(&o).contains(want), "{want:?} in {}", stderr(&o));
    }
    // in JSON mode the last line names the error and its exit code
    let mut extra = small("64", "32");
    extra.extend(["--progress", "json"]);
    let o = build(&fixture("N02.terrane"), &out, &extra);
    assert_eq!(o.status.code(), Some(1));
    let last = json_lines(&o).pop().unwrap();
    assert_eq!(last["event"], "error");
    assert_eq!(last["exit_code"], 1);
    // a resume of a build whose journal belongs to another project
    ok(&build(&fixture("N01.terrane"), &out, &small("64", "32")));
    let other = with_output(dir.path(), "dunes", "Wind Sand");
    let mut resume = small("64", "32");
    resume.push("--resume");
    let o = build(&other, &out, &resume);
    // a complete build leaves no journal: the resume is a fresh build of the other project
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1));
}

/// 256K tiles of a 16384-px tile: the output alone is far more than this disk holds.
#[test]
fn preflight_refusal_exits_3_and_plan_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("huge");
    let args = [
        "--profile",
        "World 256K",
        "--tile",
        "16384",
        "--context-res",
        "64",
        "--compute",
        "cpu",
    ];
    let o = build(&fixture("N01.terrane"), &out, &args);
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert!(stderr(&o).contains("not enough disk"), "{}", stderr(&o));
    let (p, od) = (s(&fixture("N01.terrane")), s(&out));
    let mut plan = vec!["plan", &p, "--out", &od, "--json"];
    plan.extend_from_slice(&args);
    let o = run(&plan);
    ok(&o);
    let v = stdout_json(&o);
    assert_eq!(v["preflight"]["refused"], true);
    assert_eq!(v["tiles"], 256);
}

/// Simulations of 8192 px need about 20 GiB. On a computer without that the build does not start
/// (exit code 3) and the message names the sizes that fit.
#[test]
fn a_build_without_enough_memory_exits_3_and_names_a_size_that_fits() {
    let dir = tempfile::tempdir().unwrap();
    let project = with_output(dir.path(), "alpine", "Hydraulic Erosion");
    let args = [
        "--res",
        "16384",
        "--context-res",
        "8192",
        "--compute",
        "cpu",
    ];
    let plan = run(&[&["plan", &s(&project), "--json"], &args[..]].concat());
    ok(&plan);
    let plan = stdout_json(&plan);
    let memory = plan["memory"].clone();
    assert!(memory["needed"].as_u64().unwrap() > 8 << 30, "{memory}");
    if memory["refused"] != true || plan["preflight"]["refused"] == true {
        // a large computer (`run_build` has its own test with numbers), or a full disk, which is
        // told first
        return;
    }
    assert!(memory["needed"].as_u64() > memory["free"].as_u64());
    for size in memory["smaller"].as_array().unwrap() {
        assert!(size["needed"].as_u64() <= memory["free"].as_u64(), "{size}");
    }
    let out = dir.path().join("out");
    let o = build(
        &project,
        &out,
        &[&args[..], &["--progress", "json"]].concat(),
    );
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert!(stderr(&o).contains("not enough memory"), "{}", stderr(&o));
    let lines = json_lines(&o);
    assert_eq!(lines[0], json!({"event": "phase", "phase": "load"}));
    assert!(lines.iter().any(|l| l["event"] == "memory"), "{lines:?}");
    assert_eq!(lines.last().unwrap()["exit_code"], 3);
    assert!(!out.exists());
}

/// The largest build of this file (4608 px, about 85 MiB a layer): run the tests under
/// `flock /tmp/terrane-bigeval.lock` on the shared dev machine.
#[test]
fn sigint_cancels_with_exit_2_and_resume_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let (p, o) = (s(&fixture("N01.terrane")), s(&out));
    let mut args = vec!["build", &p, "--out", &o, "--progress", "json"];
    // 4608 px in tiles of 512: three sweep blocks (one of 4096 px, two strips), so tiles of
    // the first block are journaled while the later blocks still run (about 3 s at 1 thread)
    let mut base = small("4608", "512");
    base[9] = "1";
    args.extend_from_slice(&base);
    let mut child = bin()
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut lines = BufReader::new(stdout).lines();
    let mut seen = Vec::new();
    for line in lines.by_ref() {
        let v: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let tile = v["event"] == "tile";
        seen.push(v);
        if tile {
            break;
        }
    }
    assert!(seen.iter().any(|v| v["event"] == "tile"), "{seen:?}");
    let kill = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(kill.success());
    let rest: Vec<Value> = lines
        .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
        .collect();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(2), "{rest:?}");
    let done = rest.iter().find(|v| v["event"] == "done").unwrap();
    assert_eq!(done["outcome"], "cancelled");
    assert_eq!(rest.last().unwrap()["exit_code"], 2);
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["complete"], false);

    // cache info sees the journal of the cancelled build
    let c = run(&["cache", "info", &o]);
    ok(&c);
    let info = stdout_json(&c);
    assert_eq!(info["builds"][0]["journal"]["complete"], false);
    assert!(info["builds"][0]["journal"]["tiles"].as_u64().unwrap() > 0);

    let mut resume = base.clone();
    resume.extend(["--resume", "--accept-driver-change"]);
    let r = build(&fixture("N01.terrane"), &out, &resume);
    ok(&r);
    let v = stdout_json(&r);
    assert_eq!(v["outcome"], "complete");
    assert!(v["tiles_skipped"].as_u64().unwrap() > 0, "{v}");
    assert_eq!(
        v["tiles_skipped"].as_u64().unwrap() + v["tiles_written"].as_u64().unwrap(),
        v["tiles_total"].as_u64().unwrap()
    );
    // a complete build removes its scratch folder; clear is then a no-op
    let c = run(&["cache", "clear", &o]);
    ok(&c);
    assert_eq!(stdout_json(&c)["deleted"]["builds"][0]["files"], 0);
}

#[test]
fn compute_gpu_without_an_adapter_builds_on_the_cpu_with_one_log_line() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let (p, o) = (s(&fixture("N01.terrane")), s(&out));
    let r = bin()
        .args([
            "build",
            &p,
            "--out",
            &o,
            "--res",
            "64",
            "--tile",
            "32",
            "--context-res",
            "64",
            "--compute",
            "gpu",
            "--gpu-adapter",
            "0",
        ])
        // no Vulkan driver at all: the loader finds no adapter
        .env("VK_ICD_FILENAMES", "/nonexistent/terrane-no-icd.json")
        .env_remove("TERRANE_GPU_ALLOW_SOFTWARE")
        .output()
        .unwrap();
    ok(&r);
    let err = stderr(&r);
    let gpu_lines: Vec<&str> = err
        .lines()
        .filter(|l| l.to_ascii_lowercase().contains("gpu"))
        .collect();
    assert_eq!(gpu_lines.len(), 1, "{err}");
    assert!(gpu_lines[0].contains("CPU"), "{err}");
    let v = stdout_json(&r);
    assert_eq!(v["outcome"], "complete");
    assert_eq!(v["backend"], "cpu");
}

#[test]
fn plan_prints_tiles_bytes_scratch_seconds_backends_and_threads() {
    let dir = tempfile::tempdir().unwrap();
    let (p, o) = (s(&fixture("N01.terrane")), s(&dir.path().join("o")));
    let mut args = vec!["plan", &p, "--out", &o, "--mem-budget", "1G"];
    args.extend(small("256", "64"));
    let t = run(&args);
    ok(&t);
    let text = String::from_utf8_lossy(&t.stdout);
    for want in [
        "Tiles: 16 of 64 px",
        "Bytes: output",
        "scratch",
        "Seconds:",
        "Threads: 2 of",
        "budget 1024.0 MiB",
        "cpu",
    ] {
        assert!(text.contains(want), "no {want:?} in\n{text}");
    }
    args.push("--json");
    let j = run(&args);
    ok(&j);
    let v = stdout_json(&j);
    assert_eq!(v["tiles"], 16);
    assert_eq!(v["threads"], 2);
    assert_eq!(v["bytes"]["budget"], 1u64 << 30);
    assert!(v["bytes"]["output"].as_u64().unwrap() > 0);
    assert!(v["bytes"]["scratch"].as_u64().unwrap() > 0);
    assert!(v["seconds"]["total"].as_f64().unwrap() > 0.0);
    assert_eq!(v["seconds"]["gpu_estimate"], false);
    let nodes = v["nodes"].as_array().unwrap();
    assert!(nodes.len() > 5);
    assert!(nodes.iter().all(|n| n["backend"] == "cpu"));
    // the plan writes nothing
    assert!(!dir.path().join("o").exists());
}

#[test]
fn profile_json_and_saved_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let prof = dir.path().join("p.json");
    std::fs::write(
        &prof,
        r#"{"name": "Tiny", "res": 64, "tile": 32, "context_res": 64, "threads": {"Count": 1}, "compute": "cpu_only"}"#,
    )
    .unwrap();
    let (p, pf) = (s(&fixture("N01.terrane")), s(&prof));
    let o = run(&["plan", &p, "--profile-json", &pf, "--json"]);
    ok(&o);
    let v = stdout_json(&o);
    assert_eq!(
        (v["profile"].as_str(), v["tiles"].as_u64()),
        (Some("Tiny"), Some(4))
    );
    assert_eq!(v["threads"], 1);
    assert_eq!(v["policy"], "CpuOnly");
    // a profile saved in the project under `build_profiles`
    let mut doc: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture("N01.terrane")).unwrap()).unwrap();
    doc["settings"]["build_profiles"] =
        json!([{"name": "Saved", "res": 96, "tile": 48, "context_res": 64}]);
    let saved = dir.path().join("saved.terrane");
    std::fs::write(&saved, doc.to_string()).unwrap();
    let o = run(&[
        "plan",
        &s(&saved),
        "--profile",
        "Saved",
        "--json",
        "--compute",
        "cpu",
    ]);
    ok(&o);
    let v = stdout_json(&o);
    assert_eq!(
        (v["res"].as_u64(), v["tile"].as_u64()),
        (Some(96), Some(48))
    );
}

#[test]
fn bench_times_every_node_on_the_cpu() {
    let p = s(&fixture("N01.terrane"));
    let o = run(&[
        "bench",
        &p,
        "--res",
        "64",
        "--repeat",
        "2",
        "--compute",
        "cpu",
        "--threads",
        "2",
    ]);
    ok(&o);
    let v = stdout_json(&o);
    assert_eq!(v["px"], 64 * 64);
    assert!(v["gpu"].is_null());
    assert!(v["gpu_note"].as_str().unwrap().contains("CPU"));
    let nodes = v["nodes"].as_array().unwrap();
    // every node of N01 (the Output node passes its input on, so it is the target)
    assert_eq!(nodes.len(), 14, "{v}");
    for n in nodes {
        assert!(n["cpu"]["ns_per_px"].as_f64().unwrap() > 0.0, "{n}");
        assert_eq!(n["cpu"]["backend"], "cpu");
        assert!(n["gpu"].is_null());
    }
    let one = run(&[
        "bench",
        &p,
        "--node",
        "Blur",
        "--res",
        "64",
        "--repeat",
        "1",
        "--compute",
        "cpu",
    ]);
    ok(&one);
    let v = stdout_json(&one);
    let ids: Vec<u64> = v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_u64().unwrap())
        .collect();
    assert!(ids.contains(&10) && !ids.contains(&12), "{ids:?}");
    let bad = run(&["bench", &p, "--node", "Nope", "--compute", "cpu"]);
    assert_eq!(bad.status.code(), Some(1));
}

#[test]
fn bench_runs_the_performance_check() {
    let args = ["bench", "--check", "erosion", "--res", "64"];
    let o = run(&[&args[..], &["--compute", "cpu", "--threads", "2"]].concat());
    ok(&o);
    let v = stdout_json(&o);
    let run0 = &v["checks"][0]["runs"][0];
    assert_eq!(v["checks"][0]["name"], "Erosion");
    assert_eq!((&run0["res"], &run0["end"]), (&64.into(), &"Done".into()));
    assert!(run0["nodes"].as_array().unwrap().len() > 5);
    let table = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(table.contains("Hydraulic Erosion"), "{table}");
    let bad = run(&["bench", "--check", "nope"]);
    assert_eq!(bad.status.code(), Some(1));
    assert_eq!(run(&["bench"]).status.code(), Some(1));
}

/// `bench` on both backends: lavapipe as a software adapter (needs the feature `gpu` and a
/// Vulkan loader; `TERRANE_GPU_TESTS=skip` skips it).
#[cfg(feature = "gpu")]
#[test]
fn bench_runs_on_both_backends() {
    if std::env::var("TERRANE_GPU_TESTS").is_ok_and(|v| v == "skip") {
        return;
    }
    let p = s(&fixture("N01.terrane"));
    let o = run(&[
        "bench",
        &p,
        "--res",
        "128",
        "--repeat",
        "1",
        "--compute",
        "gpu",
        "--gpu-allow-software",
    ]);
    ok(&o);
    let v = stdout_json(&o);
    assert!(v["gpu"].is_string(), "{v}");
    let nodes = v["nodes"].as_array().unwrap();
    assert!(
        nodes
            .iter()
            .all(|n| n["cpu"]["backend"] == "cpu" && n["gpu"].is_object())
    );
    assert!(
        nodes
            .iter()
            .any(|n| n["gpu"]["backend"].as_str().unwrap().starts_with("gpu")),
        "no node ran on the GPU: {v}"
    );
}

#[test]
fn convert_round_trips_and_cuts_tiles() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    ok(&build(&fixture("N01.terrane"), &out, &small("64", "32")));
    let png = out.join("n01.png");
    let tif = dir.path().join("c/n01.tif");
    let o = run(&["convert", &s(&png), &s(&tif)]);
    ok(&o);
    let v = stdout_json(&o);
    assert_eq!(
        (v["width"].as_u64(), v["kind"].as_str()),
        (Some(64), Some("height"))
    );
    let a = terrane_core::io::image_in::read_image(&png).unwrap();
    let b = terrane_core::io::image_in::read_image(&tif).unwrap();
    assert_eq!((a.w, a.h, &a.data), (b.w, b.h, &b.data));
    // raw with a range, then back to a PNG with the same range
    let r16 = dir.path().join("c/n01.r16");
    ok(&run(&["convert", &s(&tif), &s(&r16), "--range", "0:1"]));
    assert!(dir.path().join("c/n01.r16.json").is_file());
    let back = dir.path().join("c/back.png");
    ok(&run(&["convert", &s(&r16), &s(&back), "--range", "0:1"]));
    assert_eq!(
        terrane_core::io::image_in::read_image(&back).unwrap().data,
        a.data
    );
    // a tile set of 2 x 2
    let tiles = dir.path().join("tiles/t.png");
    let o = run(&["convert", &s(&png), &s(&tiles), "--tile", "32"]);
    ok(&o);
    let files = stdout_json(&o)["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 4);
    assert!(dir.path().join("tiles/t_1_1.png").is_file());
    // errors: height to WebP, a missing input, a bad range
    let bad = run(&["convert", &s(&png), &s(&dir.path().join("x.webp"))]);
    assert_eq!(bad.status.code(), Some(1));
    let bad = run(&["convert", &s(&dir.path().join("none.png")), &s(&tif)]);
    assert_eq!(bad.status.code(), Some(1));
    let bad = run(&["convert", &s(&png), &s(&tif), "--range", "4:1"]);
    assert_eq!(bad.status.code(), Some(1));
}

/// `plan --compute gpu` on lavapipe (a software adapter, allowed for the test) with an empty GPU
/// store: Noise and Blur of N01 are planned on the GPU, the others on the CPU, and without a
/// calibration the GPU time is labelled as an estimate. A build with the same flags completes.
/// Needs the feature `gpu` and a Vulkan loader; `TERRANE_GPU_TESTS=skip` skips it.
#[cfg(feature = "gpu")]
#[test]
fn plan_names_gpu_backends_and_labels_uncalibrated_gpu_times() {
    if std::env::var("TERRANE_GPU_TESTS").is_ok_and(|v| v == "skip") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("gpu-store");
    let (p, o) = (s(&fixture("N01.terrane")), s(&dir.path().join("o")));
    let gpu_args = [
        "--res",
        "256",
        "--tile",
        "128",
        "--context-res",
        "64",
        "--compute",
        "gpu",
        "--gpu-allow-software",
    ];
    let mut args = vec!["plan", &p, "--out", &o];
    args.extend(gpu_args);
    let r = bin()
        .args(&args)
        .env("TERRANE_GPU_STORE", &store)
        .output()
        .unwrap();
    ok(&r);
    let text = String::from_utf8_lossy(&r.stdout);
    assert!(text.contains("GPU times are estimates"), "{text}");
    args.push("--json");
    let r = bin()
        .args(&args)
        .env("TERRANE_GPU_STORE", &store)
        .output()
        .unwrap();
    ok(&r);
    let v = stdout_json(&r);
    assert_eq!(v["seconds"]["gpu_estimate"], true, "{v}");
    let backend = |label: &str| {
        v["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["label"] == label)
            .unwrap()["backend"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(backend("Blur").starts_with("gpu/"), "{v}");
    assert_eq!(backend("Clamp"), "cpu");
    let mut b = vec!["build", &p, "--out", &o];
    b.extend(gpu_args);
    let r = bin()
        .args(&b)
        .env("TERRANE_GPU_STORE", &store)
        .output()
        .unwrap();
    ok(&r);
    assert_eq!(stdout_json(&r)["outcome"], "complete");
}

/// Sets parameters of the Output node that [`with_output`] added.
fn set_output_params(project: &Path, params: &[(&str, Value)]) {
    let mut v: Value = serde_json::from_slice(&std::fs::read(project).unwrap()).unwrap();
    let out = v["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["type"] == "basic.output")
        .unwrap();
    for (id, value) in params {
        out["params"][*id] = value.clone();
    }
    std::fs::write(project, serde_json::to_string_pretty(&v).unwrap()).unwrap();
}

/// The Tiles layout of an Output node (verify build): a 16-bit PNG tile set with shared edges
/// reassembles to the single file, neighbours repeat their border row and column, and the
/// manifest places every tile.
#[test]
fn tile_layout_builds_a_shared_edge_tile_set_equal_to_the_single_file() {
    let tmp = tempfile::tempdir().unwrap();
    let project = with_output(tmp.path(), "canyon", "Canyon");
    let single = tmp.path().join("single");
    ok(&build(&project, &single, &small("128", "64")));
    let whole = terrane_core::io::image_in::read_image(&single.join("canyon.png")).unwrap();
    set_output_params(
        &project,
        &[
            ("layout", json!({"t": "Enum", "v": "tiles"})),
            ("tile_size", json!({"t": "Int", "v": 33})),
            ("shared_edge", json!({"t": "Bool", "v": true})),
        ],
    );
    let tiles = tmp.path().join("tiles");
    ok(&build(&project, &tiles, &small("128", "64")));
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(tiles.join("manifest.json")).unwrap()).unwrap();
    let files = manifest["files"].as_array().unwrap();
    // tiles start every 32 px (0, 32, 64, 96): 3 columns of 33 px and a last of 32 px
    assert_eq!(files.len(), 16, "{files:?}");
    for f in files {
        let m = &f["meta"];
        let px = |k: &str| m[k].as_u64().unwrap() as u32;
        let tile = terrane_core::io::image_in::read_image(&tiles.join(f["path"].as_str().unwrap()))
            .unwrap();
        assert_eq!((tile.w, tile.h), (px("w"), px("h")));
        for y in 0..tile.h {
            for x in 0..tile.w {
                assert_eq!(
                    tile.get(x, y, 0),
                    whole.get(px("x") + x, px("y") + y, 0),
                    "{f}"
                );
            }
        }
    }
    let a = terrane_core::io::image_in::read_image(&tiles.join("canyon_0_0.png")).unwrap();
    let b = terrane_core::io::image_in::read_image(&tiles.join("canyon_1_0.png")).unwrap();
    for y in 0..33 {
        assert_eq!(a.get(32, y, 0), b.get(0, y, 0), "shared column, row {y}");
    }
}

/// An Output name with folders would write outside the output folder: refused before the
/// sweep with exit code 1, nothing written.
#[test]
fn an_output_name_with_folders_is_refused_before_the_build() {
    let tmp = tempfile::tempdir().unwrap();
    let project = with_output(tmp.path(), "canyon", "Canyon");
    set_output_params(
        &project,
        &[("name", json!({"t": "Text", "v": "../escaped"}))],
    );
    let out = tmp.path().join("deep").join("out");
    let o = build(&project, &out, &small("64", "64"));
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(stderr(&o).contains("folders"), "{}", stderr(&o));
    assert!(!tmp.path().join("deep").join("escaped.png").exists());
}

/// `terrane spec make` prints each problem of a refused spec once (it printed them twice).
#[test]
fn spec_make_reports_each_problem_once() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = tmp.path().join("bad.tspec");
    std::fs::write(&spec, "terrane-spec 1\nn: basic.noise\n  bogus = 1\n").unwrap();
    let out = tmp.path().join("bad.terrane");
    let o = run(&["spec", "make", &s(&spec), "--out", &s(&out)]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        stderr(&o).matches("no parameter `bogus`").count(),
        1,
        "{}",
        stderr(&o)
    );
    assert!(!out.exists());
}

/// The image size of a project (`image_width` in its settings and the shape of its world) is the
/// size of the files; a named profile and `--res` still win, and a project without it (all of
/// version 1.1.2) builds at the size of the default profile.
#[test]
fn a_build_and_a_plan_have_the_image_size_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let old = fixture("N01.terrane");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&old).unwrap()).unwrap();
    let width = v["world"]["rect"]["max"][0].as_f64().unwrap();
    assert_eq!(v["world"]["rect"]["min"], json!([0.0, 0.0]));
    v["world"]["rect"]["max"][1] = json!(width * 60.0 / 80.0);
    v["settings"]["image_width"] = json!(80);
    let sized = dir.path().join("sized.terrane");
    std::fs::write(&sized, v.to_string()).unwrap();

    let region = |project: &Path, extra: &[&str]| {
        let path = s(project);
        let mut args = vec!["plan", path.as_str(), "--json", "--compute", "cpu"];
        args.extend(extra);
        let o = run(&args);
        ok(&o);
        stdout_json(&o)["region_px"].clone()
    };
    assert_eq!(region(&old, &[]), json!([1024, 1024]));
    assert_eq!(region(&sized, &[]), json!([80, 60]));
    assert_eq!(region(&sized, &["--res", "160"]), json!([160, 120]));
    assert_eq!(
        region(&sized, &["--profile", "Draft 1K"]),
        json!([1024, 768])
    );

    let out = dir.path().join("out");
    let o = run(&["build", &s(&sized), "--out", &s(&out), "--compute", "cpu"]);
    ok(&o);
    let image = terrane_core::io::image_in::read_image(&out.join("n01.png")).unwrap();
    assert_eq!((image.w, image.h), (80, 60));
}

/// The estimate counts the pixels that a world has, not a square of its longer side: a world of
/// 128 x 2048 px needs as much as one of 512 x 512 px.
#[test]
fn the_estimate_of_a_long_world_counts_its_real_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let base = fixture("../trial-landscape.terrane");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(base).unwrap()).unwrap();
    // Noise into Thermal Erosion, with the nodes that every build of the command has: the trial
    // nodes of the fixture need the feature `trial-nodes`, and without it nothing is estimated.
    let (noise, thermal, id) = (0, 1, 2);
    let node = |id: u32, ty: &str| {
        json!({"bypass": false, "id": id, "label": null, "override_res": null,
               "params": {}, "pos": [0.0, 0.0], "type": ty})
    };
    v["graph"]["nodes"] = json!([
        node(noise, "basic.noise"),
        node(thermal, "erosion.thermal_erosion"),
    ]);
    v["graph"]["edges"] = json!([{
        "from": {"node": noise, "port": "height"}, "slot": 0,
        "to": {"node": thermal, "port": "height"}
    }]);
    v["graph"]["next_id"] = json!(id + 1);
    v["graph"]["nodes"].as_array_mut().unwrap().push(json!({
        "bypass": false, "id": id, "label": null, "override_res": null, "pos": [0.0, 0.0],
        "type": "basic.output",
        "params": {"format": {"t": "Enum", "v": "obj"}, "name": {"t": "Text", "v": "mesh"}}
    }));
    v["graph"]["edges"].as_array_mut().unwrap().push(json!({
        "from": {"node": thermal, "port": "height"}, "slot": 0,
        "to": {"node": id, "port": "height"}
    }));
    let bytes = |w: u32, h: u32, context: &str| {
        let mut v = v.clone();
        v["world"]["rect"]["max"] = json!([1000.0, 1000.0 * f64::from(h) / f64::from(w)]);
        v["settings"]["image_width"] = json!(w);
        let project = dir.path().join(format!("{w}x{h}.terrane"));
        std::fs::write(&project, v.to_string()).unwrap();
        let o = run(&[
            "plan",
            &s(&project),
            "--json",
            "--compute",
            "cpu",
            "--context-res",
            context,
        ]);
        ok(&o);
        stdout_json(&o)["bytes"].clone()
    };
    let near = |a: &Value, b: &Value, what: &str| {
        let ratio = a[what].as_f64().unwrap() / b[what].as_f64().unwrap();
        assert!((0.7..1.4).contains(&ratio), "{what}: {a} {b}");
    };
    // the simulation has 64 x 1024 px and 256 x 256 px
    let long = bytes(128, 2048, "64");
    let square = bytes(512, 512, "256");
    assert_eq!(long["output"], square["output"], "the mesh");
    near(&long, &square, "prepare");
    near(&long, &square, "live_scratch");
    // one refine level between 64 and 1024 px across
    let long = bytes(1024, 4096, "64");
    let square = bytes(1024, 1024, "64");
    let ratio = long["refine"].as_f64().unwrap() / square["refine"].as_f64().unwrap();
    assert!(
        (3.5..4.5).contains(&ratio),
        "4 times as many pixels: {ratio}"
    );
}
