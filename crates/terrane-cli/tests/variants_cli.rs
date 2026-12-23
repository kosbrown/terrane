//! HL15: `terrane build --variants N [--vary NODE]` end to end through the real binary.
//!
//! The definition of done: variant i is the same for any thread count and on a resume, and the
//! project copied into each variant folder rebuilds to the same outputs. The project is the N01
//! example (two noise nodes with seeds, a 16-bit PNG Output node); builds run at 128-1024 px.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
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

fn n01() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/m2/N01.terrane")
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn ok(o: &Output) {
    assert!(
        o.status.success(),
        "exit {:?}: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
}

/// `res` px, tiles of `tile`, context 64, CPU, `threads` threads.
fn small(res: u32, tile: u32, threads: u32) -> Vec<String> {
    [
        "--res",
        &res.to_string(),
        "--tile",
        &tile.to_string(),
        "--context-res",
        "64",
        "--compute",
        "cpu",
        "--threads",
        &threads.to_string(),
    ]
    .map(str::to_string)
    .to_vec()
}

fn build(project: &Path, out: &Path, extra: &[String]) -> Output {
    bin()
        .args(["build", &s(project), "--out", &s(out)])
        .args(extra)
        .output()
        .unwrap()
}

fn with(mut v: Vec<String>, more: &[&str]) -> Vec<String> {
    v.extend(more.iter().map(|m| m.to_string()));
    v
}

fn json_lines(o: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l:?}: {e}")))
        .collect()
}

fn read(p: &Path) -> Vec<u8> {
    std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn manifest(dir: &Path) -> Value {
    serde_json::from_slice(&read(&dir.join("manifest.json"))).unwrap()
}

#[test]
fn variants_build_into_folders_and_differ() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let o = build(&n01(), &out, &with(small(128, 64, 2), &["--variants", "3"]));
    ok(&o);
    let summary: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(summary["outcome"], "complete");
    assert_eq!(summary["variants"].as_array().unwrap().len(), 3);
    let top = manifest(&out);
    assert_eq!(top["complete"], true);
    let mut pngs = Vec::new();
    for i in 1..=3 {
        let v = out.join(format!("variant-0{i}"));
        assert!(v.join("N01.terrane").is_file(), "project copy {i}");
        assert_eq!(manifest(&v)["complete"], true);
        pngs.push(read(&v.join("n01.png")));
        let listed = format!("variant-0{i}/n01.png");
        assert!(
            summary["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == &Value::from(listed.clone())),
            "{listed}"
        );
    }
    assert_ne!(pngs[0], pngs[1]);
    assert_ne!(pngs[1], pngs[2]);
    // the seeds are recorded in the output folder's manifest
    let seeds = &top["info"]["variants"]["variants"][0]["seeds"];
    assert_eq!(seeds.as_object().unwrap().len(), 3, "{seeds}");
}

#[test]
fn variants_do_not_depend_on_threads_and_copies_rebuild_the_same_files() {
    let dir = tempfile::tempdir().unwrap();
    let one = dir.path().join("t1");
    let two = dir.path().join("t3");
    ok(&build(
        &n01(),
        &one,
        &with(small(256, 64, 1), &["--variants", "2"]),
    ));
    ok(&build(
        &n01(),
        &two,
        &with(small(256, 64, 3), &["--variants", "2"]),
    ));
    for v in ["variant-01", "variant-02"] {
        assert_eq!(
            read(&one.join(v).join("n01.png")),
            read(&two.join(v).join("n01.png")),
            "{v}"
        );
        // the copy of the project builds to the same file without --variants
        let again = dir.path().join(format!("{v}-again"));
        ok(&build(
            &one.join(v).join("N01.terrane"),
            &again,
            &small(256, 64, 2),
        ));
        assert_eq!(
            read(&one.join(v).join("n01.png")),
            read(&again.join("n01.png")),
            "{v}"
        );
    }
}

#[test]
fn vary_limits_the_change_to_named_nodes() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let o = build(
        &n01(),
        &out,
        &with(small(128, 64, 2), &["--variants", "1", "--vary", "0"]),
    );
    ok(&o);
    let top = manifest(&out);
    let seeds = top["info"]["variants"]["variants"][0]["seeds"]
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(seeds.keys().collect::<Vec<_>>(), ["0.seed"]);
    assert_eq!(top["info"]["variants"]["vary"], serde_json::json!([0]));
    // a node without a Seed parameter, and --vary without --variants, are usage errors
    let bad = build(
        &n01(),
        &dir.path().join("bad"),
        &with(small(128, 64, 2), &["--variants", "2", "--vary", "3"]),
    );
    assert_eq!(bad.status.code(), Some(1));
    let alone = build(
        &n01(),
        &dir.path().join("bad2"),
        &with(small(128, 64, 2), &["--vary", "0"]),
    );
    assert_eq!(alone.status.code(), Some(1), "usage error");
    assert!(String::from_utf8_lossy(&alone.stderr).contains("--variants"));
    let zero = build(
        &n01(),
        &dir.path().join("bad3"),
        &with(small(128, 64, 2), &["--variants", "0"]),
    );
    assert!(!zero.status.success());
}

/// SIGINT while the second variant runs: exit 2, an incomplete top manifest; the resume skips
/// the finished first variant, finishes the second and equals an uninterrupted build.
#[test]
fn a_cancelled_variant_build_resumes_to_the_same_files() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let args = with(
        small(1024, 128, 2),
        &["--variants", "2", "--progress", "json"],
    );
    let mut child = bin()
        .args(["build", &s(&n01()), "--out", &s(&out)])
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut lines = Vec::new();
    for line in BufReader::new(stdout).lines() {
        let line = line.unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        let second = v["event"] == "variant" && v["index"] == 2;
        lines.push(v);
        if second {
            let pid = child.id().to_string();
            let st = Command::new("kill").args(["-INT", &pid]).status().unwrap();
            assert!(st.success());
        }
    }
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(2), "{lines:?}");
    let last = lines.last().unwrap();
    assert_eq!(last["event"], "error");
    let done = lines.iter().find(|l| l["event"] == "done").unwrap();
    assert_eq!(done["outcome"], "cancelled");
    assert_eq!(manifest(&out)["complete"], false);
    assert_eq!(manifest(&out.join("variant-01"))["complete"], true);

    let resume = build(&n01(), &out, &with(args.clone(), &["--resume"]));
    ok(&resume);
    let lines = json_lines(&resume);
    let variants: Vec<&Value> = lines.iter().filter(|l| l["event"] == "variant").collect();
    assert_eq!(variants.len(), 2);
    assert_eq!(variants[0]["skipped"], true);
    assert_eq!(variants[1]["skipped"], false);
    assert_eq!(lines.last().unwrap()["outcome"], "complete");
    assert_eq!(manifest(&out)["complete"], true);

    let fresh = dir.path().join("fresh");
    ok(&build(&n01(), &fresh, &args));
    for v in ["variant-01", "variant-02"] {
        assert_eq!(
            read(&out.join(v).join("n01.png")),
            read(&fresh.join(v).join("n01.png")),
            "{v}"
        );
    }
}
