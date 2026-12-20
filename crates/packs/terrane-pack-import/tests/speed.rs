//! Speed figures of the Import node (plan 2.3 rule 11), for the docs page and the handoff note.
//! Ignored by default (timings, not checks):
//!
//! ```sh
//! cargo test -p terrane-pack-import --test speed -- --ignored --nocapture
//! ```
//!
//! The node reads and decodes its file at every evaluation, so the cost per pixel depends on
//! the file size against the request size. Figures: 1024 x 1024 pixels of 8 m on the fixture
//! world, one thread, the fixture files of `tests/fixtures/m2/N09-files/`.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::Instant;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::threads::EvalPool;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::{DRect, Region};
use terrane_core::world::WorldInfo;
use terrane_pack_import::import::{Import, SPEC};

const SIZE: u32 = 1024;

fn file(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/m2/N09-files")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

/// Best of 3 single-thread runs, in ns per pixel.
fn ns_per_px(p: &Params, threads: u32) -> f64 {
    ns_per_px_of(p, threads, &[])
}

/// Best of 3 runs with only the outputs `want` (all when empty), in ns per pixel.
fn ns_per_px_of(p: &Params, threads: u32, want: &[&str]) -> f64 {
    let w = WorldInfo {
        rect: DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(8192.0)),
        ..WorldInfo::default()
    };
    let out = Region::on_grid(8.0, 0, 0, SIZE, SIZE);
    let pool = EvalPool::new("speed", threads, 0).unwrap();
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut b = MemBackend::new(&SPEC, out)
            .with_world(w.clone())
            .with_params(p)
            .unwrap();
        if !want.is_empty() {
            b = b.want(want);
        }
        let t = Instant::now();
        pool.install(|| b.run(&Import).unwrap());
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / out.pixel_count() as f64
}

#[test]
#[ignore = "timings"]
fn speed() {
    let base = Params::defaults(SPEC.params);
    let cases: Vec<(&str, Params)> = vec![
        ("no file", base.clone()),
        (
            "PNG 16-bit 384 px, bicubic",
            base.clone()
                .with("file", ParamValue::FilePath(file("heightmap16.png"))),
        ),
        (
            "PNG 16-bit 384 px, nearest",
            base.clone()
                .with("file", ParamValue::FilePath(file("heightmap16.png")))
                .with("filter", ParamValue::Enum("nearest".into())),
        ),
        (
            "WebP 8-bit 256 px, deband",
            base.clone()
                .with("file", ParamValue::FilePath(file("heightmap8.webp"))),
        ),
        (
            "SVG at 2048 px",
            base.clone()
                .with("file", ParamValue::FilePath(file("drawing.svg"))),
        ),
        (
            "SVG at 2048 px, deband on",
            base.clone()
                .with("file", ParamValue::FilePath(file("drawing.svg")))
                .with("deband", ParamValue::Enum("on".into())),
        ),
        (
            "OBJ volcano 4.6 k triangles",
            base.clone()
                .with("file", ParamValue::FilePath(file("volcano.obj"))),
        ),
    ];
    for (name, p) in &cases {
        println!(
            "{name:32} {:8.1} ns/px (1 thread) {:8.1} ns/px (4 threads) {:8.1} ns/px (height only, 1 thread)",
            ns_per_px(p, 1),
            ns_per_px(p, 4),
            ns_per_px_of(p, 1, &["height"])
        );
    }
}
