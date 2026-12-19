//! Speeds of the docs page (`docs/nodes/ice.md`). Ignored: run by hand,
//! `cargo test -p terrane-pack-ice --test speed -- --ignored --nocapture`.
//!
//! `prepare` at S on a 16 km world (default params, a ridged mountain bed), and the tile
//! phase on a 1024 x 1024 request 4x finer than S. Pack Ice is pointwise: one 1024 x 1024
//! request over a coast.

#![allow(clippy::unwrap_used)]

use std::time::Instant;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_ice::{carve, floes, flow};

fn mountains(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        let a = fmath::sin64(p.x / 1900.0) * fmath::cos64(p.y / 2300.0);
        (1500.0 + 1200.0 * (1.0 - 2.0 * a.abs()) + 120.0 * fmath::sin64(p.x / 170.0 + p.y / 230.0))
            as f32
    })
}

fn time_node(name: &str, node: &dyn Node, spec: &'static NodeSpec, s: u32) {
    let w = WorldInfo::default();
    let p = prepare_region(&w, s);
    let mut params = Params::defaults(spec.params);
    params.set("sim_res", ParamValue::Int(i64::from(s)));
    let t = Instant::now();
    let g: GlobalState = MemBackend::new(spec, p)
        .with_world(w.clone())
        .with_params(&params)
        .unwrap()
        .input("height", mountains(p))
        .run_prepare(node)
        .unwrap();
    let prep = t.elapsed().as_secs_f64();
    let fine = w.px_for_res(4 * s);
    let r = Region::on_grid(fine, 1000, 1000, 1024, 1024);
    let mut b = MemBackend::new(spec, r)
        .with_world(w)
        .with_params(&params)
        .unwrap()
        .global(g)
        .input("height", mountains(r));
    let t = Instant::now();
    b.run(node).unwrap();
    let tile = t.elapsed().as_secs_f64();
    println!(
        "{name}: prepare at S {s}: {prep:.2} s; tile phase 1024 x 1024 at 4x: {tile:.3} s ({:.0} ns/px wall)",
        tile * 1e9 / (1024.0 * 1024.0)
    );
}

#[test]
#[ignore]
fn speed_table() {
    for s in [256, 512] {
        time_node("Ice Flow", &flow::IceFlow, &flow::SPEC, s);
        time_node("Ice Carve", &carve::IceCarve, &carve::SPEC, s);
    }
    let w = WorldInfo::default();
    let r = Region::on_grid(w.px_for_res(4096), 0, 0, 1024, 1024);
    let coast = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        (-60.0 + 80.0 * fmath::sin64(p.x / 700.0) * fmath::cos64(p.y / 900.0)) as f32
    });
    let params = Params::defaults(floes::SPEC.params);
    let mut b = MemBackend::new(&floes::SPEC, r)
        .with_world(w)
        .with_params(&params)
        .unwrap()
        .input("height", coast);
    let t = Instant::now();
    b.run(&floes::PackIce).unwrap();
    let tile = t.elapsed().as_secs_f64();
    println!(
        "Pack Ice: 1024 x 1024: {tile:.3} s ({:.0} ns/px wall)",
        tile * 1e9 / (1024.0 * 1024.0)
    );
}
