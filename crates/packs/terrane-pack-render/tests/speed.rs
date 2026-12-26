//! Speed figures of the render nodes, for the docs page and the handoff note. Ignored by default
//! (timings, not checks):
//!
//! ```sh
//! cargo test -p terrane-pack-render --test speed -- --ignored --nocapture
//! ```
//!
//! Light Bake runs through `MemBackend` on 1024 x 1024 pixels of 16 m (a 16 km world at 1024)
//! with the whole-world context field at 1024, single-threaded and with 4 threads, best of 2.
//! Camera View's Render action renders a 960 x 540 picture of the same terrain (with the bake of
//! the whole terrain) and reports the two stages; Relief Shade runs on the same pixels with a
//! colour and an occlusion input; the peak memory of the process is printed last.

#![allow(clippy::unwrap_used)]

use std::time::Instant;
use terrane_core::ctx::{MemBackend, Quality, ViewInfo};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_render::camera_view::{CameraView, RENDER};
use terrane_pack_render::light_bake::LightBake;
use terrane_pack_render::relief_shade::ReliefShade;

const PX: f64 = 16.0;
const N: u32 = 1024;

/// Hills of four wave lengths (the same terrain as the datamaps speed table).
fn terrain(x: f64, y: f64) -> f32 {
    let mut h = 1000.0;
    for (k, (l, a)) in [
        (6000.0, 600.0),
        (2900.0, 300.0),
        (1300.0, 140.0),
        (700.0, 60.0),
    ]
    .iter()
    .enumerate()
    {
        let t = std::f64::consts::TAU / l;
        let c = k as f64 * 0.7;
        h += a * fmath::sin64(x * t + c) * fmath::cos64(y * t * 0.9 - c);
    }
    h as f32
}

fn field(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        terrain(p.x, p.y)
    })
}

fn bake_ns_per_px(p: &Params, q: Quality, threads: u32) -> f64 {
    let r = Region::on_grid(PX, 0, 0, N, N);
    let halo = (LightBake.halo_m(p, PX, "height") / PX).ceil() as u32;
    let h = field(r.expand_px(halo));
    let ctx = field(Region::on_grid(PX, -51, -51, N + 102, N + 102));
    let pool = EvalPool::new("speed", threads, 0).unwrap();
    let mut best = f64::MAX;
    for _ in 0..2 {
        let mut b = MemBackend::new(LightBake.spec(), r)
            .with_params(p)
            .unwrap()
            .with_quality(q)
            .input("height", h.clone())
            .coarse_input("height", ctx.clone());
        let t = Instant::now();
        pool.install(|| b.run(&LightBake).unwrap());
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / (N as f64 * N as f64)
}

fn relief_shade_ns_per_px(threads: u32) -> f64 {
    let r = Region::on_grid(PX, 0, 0, N, N);
    let h = field(r.expand_px(1));
    let color = Field::filled(FieldKind::Color, r, 0.4);
    let occlusion = Field::filled(FieldKind::Mask, r, 0.8);
    let p = Params::defaults(ReliefShade.spec().params);
    let pool = EvalPool::new("speed", threads, 0).unwrap();
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut b = MemBackend::new(ReliefShade.spec(), r)
            .with_params(&p)
            .unwrap()
            .input("height", h.clone())
            .input("color", color.clone())
            .input("occlusion", occlusion.clone());
        let t = Instant::now();
        pool.install(|| b.run(&ReliefShade).unwrap());
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / (N as f64 * N as f64)
}

#[test]
#[ignore]
fn speed_table() {
    let d = Params::defaults(LightBake.spec().params);
    let cases = [
        (
            "Light Bake, Preview, one bounce",
            d.clone(),
            Quality::Preview,
        ),
        ("Light Bake, Final, one bounce", d.clone(), Quality::Final),
        (
            "Light Bake, Preview, bounces off",
            d.clone().with("bounces", ParamValue::Enum("off".into())),
            Quality::Preview,
        ),
        (
            "Light Bake, Preview, two bounces",
            d.clone().with("bounces", ParamValue::Enum("two".into())),
            Quality::Preview,
        ),
    ];
    println!("| Node | 1 thread ns/px | 4 threads ns/px |");
    for (name, p, q) in cases {
        let t1 = bake_ns_per_px(&p, q, 1);
        let t4 = bake_ns_per_px(&p, q, 4);
        println!("| {name} | {t1:.0} | {t4:.0} |");
    }
    println!(
        "| Relief Shade, colour and occlusion | {:.1} | {:.1} |",
        relief_shade_ns_per_px(1),
        relief_shade_ns_per_px(4)
    );
    render_times();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status.lines().find(|l| l.starts_with("VmHWM"));
    println!("peak memory: {}", peak.unwrap_or("VmHWM ?"));
}

/// Seconds of the bake and the ray-march of a 960 x 540 render (4 threads).
fn render_times() {
    let r = Region::on_grid(PX, 0, 0, N, N);
    let dir = tempfile::tempdir().unwrap();
    let pool = EvalPool::new("speed", 4, 0).unwrap();
    for (name, p) in [
        ("perspective, 4 samples", Params::new()),
        (
            "perspective, 4 samples, fog with light shafts",
            Params::new()
                .with("fog", ParamValue::Float(1.0))
                .with("light_shafts", ParamValue::Bool(true)),
        ),
        (
            "perspective, 16 samples, all passes",
            Params::new()
                .with("samples", ParamValue::Enum("sixteen".into()))
                .with("passes", ParamValue::Enum("all".into())),
        ),
    ] {
        let p = p
            .with("width", ParamValue::Int(960))
            .with("height", ParamValue::Int(540));
        let mut b = MemBackend::new(CameraView.spec(), r)
            .with_params(&p)
            .unwrap()
            .with_quality(Quality::Final)
            .input("height", field(r));
        let t = Instant::now();
        pool.install(|| {
            b.run_action(
                &CameraView,
                RENDER,
                ViewInfo::default(),
                Some(dir.path().to_path_buf()),
            )
            .unwrap()
        });
        let stat = |k: &str| {
            b.stats()
                .iter()
                .find(|(n, _)| *n == k)
                .map_or(0.0, |(_, v)| *v)
        };
        println!(
            "Render 960 x 540 of 1024^2 ({name}): bake {:.1} s, render {:.1} s, total with files {:.1} s",
            stat("bake_seconds"),
            stat("render_seconds"),
            t.elapsed().as_secs_f64()
        );
    }
}
