//! Speed figures of the datamaps nodes (plan 2.3 rule 11), for the docs page and the handoff
//! note. Ignored by default (timings, not checks):
//!
//! ```sh
//! cargo test -p terrane-pack-datamaps --test speed -- --ignored --nocapture
//! ```
//!
//! Every node runs through `MemBackend` on 1024 x 1024 pixels of 16 m (a 16 km world at 1024),
//! single-threaded and with 4 threads, best of 3. The far-field nodes get the whole-world
//! context field at 1024 (the direct preview case: context = request resolution).

#![allow(clippy::unwrap_used)]

use std::time::Instant;
use terrane_core::ctx::{MemBackend, Quality};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_datamaps::{
    curvature, direction_hue, occlusion, slope, soil_cover, sun_exposure, sun_shadow,
};

const PX: f64 = 16.0;
const N: u32 = 1024;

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

fn time(node: &dyn Node, p: &Params, q: Quality, threads: u32) -> f64 {
    let r = Region::on_grid(PX, 0, 0, N, N);
    let halo = (node.halo_m(p, PX, "height") / PX).ceil() as u32;
    let h = field(r.expand_px(halo));
    let ctx = field(Region::on_grid(PX, -51, -51, N + 102, N + 102));
    let pool = EvalPool::new("speed", threads, 0).unwrap();
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut b = MemBackend::new(node.spec(), r)
            .with_params(p)
            .unwrap()
            .with_quality(q)
            .input("height", h.clone());
        if !node.spec().context_inputs.is_empty() {
            b = b.coarse_input("height", ctx.clone());
        }
        let t = Instant::now();
        pool.install(|| b.run(node).unwrap());
        best = best.min(t.elapsed().as_secs_f64());
    }
    best * 1e9 / (N as f64 * N as f64)
}

#[test]
#[ignore]
fn speed_table() {
    let d = |n: &dyn Node| Params::defaults(n.spec().params);
    let cases: Vec<(&str, Box<dyn Node>, Params, Quality)> = vec![
        (
            "Slope (scale 0)",
            Box::new(slope::Slope),
            d(&slope::Slope),
            Quality::Final,
        ),
        (
            "Slope (scale 100 m)",
            Box::new(slope::Slope),
            d(&slope::Slope).with("scale", ParamValue::Float(100.0)),
            Quality::Final,
        ),
        (
            "Curvature (scale 50 m)",
            Box::new(curvature::Curvature),
            d(&curvature::Curvature),
            Quality::Final,
        ),
        (
            "Occlusion (1500 m) Preview",
            Box::new(occlusion::Occlusion),
            d(&occlusion::Occlusion),
            Quality::Preview,
        ),
        (
            "Occlusion (1500 m) Final",
            Box::new(occlusion::Occlusion),
            d(&occlusion::Occlusion),
            Quality::Final,
        ),
        (
            "Occlusion (5000 m) Final",
            Box::new(occlusion::Occlusion),
            d(&occlusion::Occlusion).with("radius", ParamValue::Float(5000.0)),
            Quality::Final,
        ),
        (
            "Sun Shadow",
            Box::new(sun_shadow::SunShadow),
            d(&sun_shadow::SunShadow),
            Quality::Final,
        ),
        (
            "Sun Exposure (12 samples)",
            Box::new(sun_exposure::SunExposure),
            d(&sun_exposure::SunExposure),
            Quality::Final,
        ),
        (
            "Sun Exposure (no shadows)",
            Box::new(sun_exposure::SunExposure),
            d(&sun_exposure::SunExposure).with("shadows", ParamValue::Bool(false)),
            Quality::Final,
        ),
        (
            "Soil Cover",
            Box::new(soil_cover::SoilCover),
            d(&soil_cover::SoilCover),
            Quality::Final,
        ),
        (
            "Direction Hue (height)",
            Box::new(direction_hue::DirectionHue),
            d(&direction_hue::DirectionHue),
            Quality::Final,
        ),
    ];
    println!("| Node | 1 thread ns/px | 4 threads ns/px |");
    println!("|---|---:|---:|");
    for (name, node, p, q) in cases {
        let t1 = time(node.as_ref(), &p, q, 1);
        let t4 = time(node.as_ref(), &p, q, 4);
        println!("| {name} | {t1:.0} | {t4:.0} |");
    }
}
