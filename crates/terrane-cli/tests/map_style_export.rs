//! Map styles, lane NATURAL (design `docs/dev/map-styles/design.md`, part A.4): the final
//! colour image of the Natural demo project (`assets/examples/map-styles/archipelago.terrane`)
//! has the same pixels through `terrane build` (the colour Output) and through `terrane eval`
//! (the same Output node, port `color`), so the image a user exports is the image of a build.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use terrane_core::io::image_in::decode_png;

/// Pixels across of the test build: small, so the erosion and the water stay quick.
const RES: &str = "256";
/// Simulation resolution of the erosion and the water in the test copy (the demo asks for
/// 1024, which is slow for a test).
const SIM_RES: i64 = 256;
/// Context resolution of both runs (`terrane eval` uses the engine default, 4096 px, so the
/// build is given the same).
const CONTEXT_RES: &str = "4096";
/// Label of the colour Output node of the demo project.
const OUTPUT_LABEL: &str = "Natural map";
/// File the colour Output writes in a build (its Name setting plus the format's extension).
const OUTPUT_FILE: &str = "natural.png";

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/examples/map-styles/archipelago.terrane")
}

/// A copy of the demo in `dir` whose simulations run at [`SIM_RES`].
fn quick_copy(dir: &Path) -> PathBuf {
    let text = std::fs::read_to_string(demo()).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut patched = 0;
    for n in v["graph"]["nodes"].as_array_mut().unwrap() {
        if let Some(p) = n["params"].get_mut("sim_res") {
            *p = serde_json::json!({"t": "Int", "v": SIM_RES});
            patched += 1;
        }
    }
    assert!(
        patched >= 2,
        "the demo sets the simulation resolution of its erosion and water"
    );
    let path = dir.join("archipelago.terrane");
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    path
}

fn run(args: &[&str]) -> Output {
    let o = Command::new(env!("CARGO_BIN_EXE_terrane"))
        .env_remove("TERRANE_THREADS")
        .env_remove("TERRANE_COMPUTE")
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "terrane {args:?}: exit {:?}: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
    o
}

/// The one file named `name` under `dir` (a build may put Outputs in sub-folders).
fn find(dir: &Path, name: &str) -> PathBuf {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.file_name().is_some_and(|n| n == name) {
                return p;
            }
        }
    }
    panic!("no {name} under {}", dir.display());
}

#[test]
fn natural_colour_image_is_the_same_through_build_and_eval() {
    let tmp = tempfile::tempdir().unwrap();
    let project = quick_copy(tmp.path()).display().to_string();
    let build_dir = tmp.path().join("build");
    let eval_png = tmp.path().join("eval.png");
    let (b, e) = (
        build_dir.display().to_string(),
        eval_png.display().to_string(),
    );
    let threads = ["--compute", "cpu", "--threads", "2"];
    let mut build = vec!["build", &project, "--out", &b, "--res", RES];
    build.extend(["--context-res", CONTEXT_RES]);
    build.extend(threads);
    run(&build);
    let mut eval = vec!["eval", &project, "--node", OUTPUT_LABEL, "--port", "color"];
    eval.extend(["--res", RES, "--out", &e]);
    eval.extend(threads);
    run(&eval);

    // The two files may differ in their metadata (the build stamps its own), so the test
    // compares the decoded pixels.
    let built = pixels(&find(&build_dir, OUTPUT_FILE));
    let evaluated = pixels(&eval_png);
    assert_eq!(
        built.0,
        [256, 256, 4],
        "an 8-bit RGBA image of the asked size"
    );
    assert!(
        built == evaluated,
        "build and eval give different colour images"
    );
}

/// Width, height and channels of a PNG file, and its samples.
fn pixels(path: &Path) -> ([u32; 3], Vec<f32>) {
    let img = decode_png(&std::fs::read(path).unwrap()).unwrap();
    ([img.w, img.h, img.channels as u32], img.data)
}
