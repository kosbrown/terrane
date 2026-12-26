//! Globe view (`docs/dev/globe/design.md` 7.4): the terrain wrapped onto a globe.
//!
//! Runs `terrane-app --offscreen` (UI tier A, the kittest host on lavapipe) with the UI script
//! `tests/ui/globe_view.jsonl` on the Planet / Material Tile template (a 2:1 planet map made with
//! Sphere Noise). The script switches the Globe view on with Alt+G, turns and zooms the globe,
//! looks at both poles, saves and opens the document again (the globe stays) and shows the hint
//! on a square terrain. The script checks the disc in the viewport pane by pixel; this test
//! checks the exit code and that the screenshots change with the globe and its camera.
//!
//! The last part of the script opens `tests/fixtures/trial-landscape.terrane`, which uses the
//! trial nodes. So this test runs only with the feature `trial-nodes`, like the UI suite
//! (`tests/ui/_harness/run.sh` builds the app with it and runs the same script):
//! `cargo test -p terrane-app --features trial-nodes --test globe_view`.

#![cfg(feature = "trial-nodes")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Mean absolute difference per channel (0 ... 255) of two images of the same size.
fn mean_diff(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: u64 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    sum as f64 / a.as_raw().len().max(1) as f64
}

#[test]
fn the_planet_template_wraps_onto_a_globe() {
    let root = root();
    let script = root.join("tests/ui/globe_view.jsonl");
    let out = tempfile::tempdir().expect("temp dir");
    let xdg = out.path().join("xdg");
    let status = Command::new(env!("CARGO_BIN_EXE_terrane-app"))
        .args([
            "--offscreen",
            "--window-size",
            "1600x1000",
            "--exit-after-script",
        ])
        .arg("--script")
        .arg(&script)
        .env("TERRANE_SCRIPT_OUT", out.path())
        .env("TERRANE_UI_TIER", "a")
        .env("TERRANE_SOFTWARE_FRAME_MS", "35")
        .env("XDG_STATE_HOME", xdg.join("state"))
        .env("XDG_CONFIG_HOME", xdg.join("config"))
        .env("XDG_DATA_HOME", xdg.join("data"))
        .env_remove("TERRANE_THREADS")
        .status()
        .expect("start terrane-app");
    let failure = std::fs::read_to_string(out.path().join("failure.json")).unwrap_or_default();
    assert!(status.success(), "script failed: {status}; {failure}");
    let load = |n: &str| {
        image::open(out.path().join(n))
            .unwrap_or_else(|e| panic!("{n}: {e}"))
            .to_rgba8()
    };
    // The script checks the disc in the viewport pane (centre pixel not the background,
    // corner pixels the background); here the images must differ where the globe is.
    let flat = load("flat_planet.png");
    let globe = load("globe_planet.png");
    let north = load("globe_north_pole.png");
    let south = load("globe_south_pole.png");
    assert!(mean_diff(&flat, &globe) > 1.0, "the globe changes the view");
    assert!(mean_diff(&north, &south) > 0.5, "the two poles differ");
    assert!(
        mean_diff(&load("globe_reopened.png"), &globe) > 0.0,
        "the reopened globe looks from the east"
    );
}
