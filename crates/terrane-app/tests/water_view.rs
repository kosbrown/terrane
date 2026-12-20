//! HA1: water shows with the height view (View > Water).
//!
//! Runs `terrane-app --offscreen` (UI tier A, the kittest host on lavapipe) with the UI script
//! `tests/ui/water_view.jsonl` on the water fixture `tests/fixtures/m2/N12.terrane`. The script
//! views the height of Water Bodies with Water off (no water drawn: probe
//! `/panels/viewport/backend/water_nodes` is 0), switches Water on in the inspector's View tab
//! (water drawn: the probe is at least 1), views a node without water (no water, no error) and
//! switches Water off again. This test checks the exit code and that the two screenshots of the
//! same height differ where the lakes are.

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

/// Pixels whose blue channel clearly beats red and green (water) in `img`.
fn bluish(img: &image::RgbaImage) -> usize {
    img.pixels()
        .filter(|p| {
            let [r, g, b, _] = p.0;
            u16::from(b) > u16::from(r) + 30 && b > g
        })
        .count()
}

#[test]
fn the_water_of_water_bodies_shows_on_its_height() {
    let root = root();
    let script = root.join("tests/ui/water_view.jsonl");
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
    let (off, on, dry) = (
        load("water_off.png"),
        load("water_on.png"),
        load("water_dry_node.png"),
    );
    // Water on changes the image of the same height, and adds water-coloured pixels
    assert!(
        mean_diff(&off, &on) > 0.2,
        "water changes the image: {}",
        mean_diff(&off, &on)
    );
    assert!(
        bluish(&on) > bluish(&off) + 500,
        "lakes: {} water pixels with Water on, {} off",
        bluish(&on),
        bluish(&off)
    );
    // the node without water has no more water pixels than the dry height
    assert!(
        bluish(&dry) < bluish(&on),
        "no water on a node without water"
    );
}
