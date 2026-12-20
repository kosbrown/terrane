//! Speeds of the docs page (`docs/nodes/aeolian.md`). Ignored: run by hand in release,
//! `cargo test --release -p terrane-pack-aeolian --test speed -- --ignored --nocapture`.
//!
//! `prepare` at S on a 16 km world (default params, a gentle bed), and the tile phase on a
//! 1024 x 1024 request 4x finer than S (input on the padded region given, upstream excluded).

#![allow(clippy::unwrap_used)]

use std::time::Instant;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_aeolian::{sand, snow};

fn terrain(r: Region, base: f32, amp: f32) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        base + amp * (fmath::sin64(p.x / 1900.0) * fmath::cos64(p.y / 2300.0)) as f32
            + 0.1 * amp * (fmath::sin64(p.x / 170.0 + p.y / 230.0)) as f32
    })
}

fn time_node(name: &str, node: &dyn Node, spec: &'static NodeSpec, s: u32, base: f32, amp: f32) {
    let w = WorldInfo::default();
    let p = prepare_region(&w, s);
    let params = Params::defaults(spec.params);
    let t = Instant::now();
    let g: GlobalState = MemBackend::new(spec, p)
        .with_world(w.clone())
        .with_params(&params)
        .unwrap()
        .input("height", terrain(p, base, amp))
        .run_prepare(node)
        .unwrap();
    let prep = t.elapsed().as_secs_f64();
    let fine = w.px_for_res(4 * s);
    let r = Region::on_grid(fine, 1000, 1000, 1024, 1024);
    let halo = (node.halo_m(&params, fine, "height") / fine).ceil() as u32;
    let wr = r.expand_px(halo);
    let mut b = MemBackend::new(spec, r)
        .with_world(w)
        .with_params(&params)
        .unwrap()
        .global(g)
        .input("height", terrain(wr, base, amp));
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
    for s in [512, 1024] {
        time_node("Wind Sand", &sand::WindSand, &sand::SPEC, s, 100.0, 20.0);
        time_node(
            "Snow Cover",
            &snow::SnowCover,
            &snow::SPEC,
            s,
            1200.0,
            900.0,
        );
    }
}
