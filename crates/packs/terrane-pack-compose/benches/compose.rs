//! Criterion benches of the compose nodes on 512 x 512 pixels of 16 m (all threads).
//! `cargo bench -p terrane-pack-compose --bench compose`. The single-thread figures of the docs
//! come from `tests/speed.rs`.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use terrane_core::ctx::MemBackend;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{Node, plan_inputs};
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params, Transform2D};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_compose::detail_transfer::DetailTransfer;
use terrane_pack_compose::layer_stack::{ITEM, LayerStack};
use terrane_pack_compose::placement::Placement;

fn noise(r: Region, salt: u32) -> Field {
    let [ix, iy] = r.world_px();
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        500.0 * hash_unit(3, salt, ix + x as i64, iy + y as i64, 0)
    })
}

fn backend(node: &dyn Node, p: &Params, slots: usize) -> MemBackend {
    let w = WorldInfo::default();
    let out = Region::on_grid(16.0, 33, 21, 512, 512);
    let mut b = MemBackend::new(node.spec(), out).with_params(p).unwrap();
    for (k, q) in plan_inputs(node, p, out, &w).iter().enumerate() {
        if node.spec().input(q.input).unwrap().variadic {
            for s in 0..slots {
                b = b.input(q.input, noise(q.region, (k * 8 + s) as u32));
            }
        } else {
            let f = noise(q.region, k as u32);
            b = b.input(q.input, f.clone()).fetch_source(q.input, f);
        }
    }
    b.declare_plan(node)
}

fn turned() -> ParamValue {
    ParamValue::Transform2D(Transform2D {
        translate: [300.0, -200.0],
        rotate_deg: 45.0,
        scale: [1.0, 1.0],
    })
}

fn benches(c: &mut Criterion) {
    let p = Params::defaults(Placement.spec().params).with("transform", turned());
    let mut b = backend(&Placement, &p, 0);
    c.bench_function("placement_45_bicubic_512", |x| {
        x.iter(|| b.run(&Placement).unwrap())
    });
    let items = vec![Params::defaults(ITEM).with("transform", turned()); 3];
    let p = Params::defaults(LayerStack.spec().params).with("layers", ParamValue::List(items));
    let mut b = backend(&LayerStack, &p, 3);
    c.bench_function("layer_stack_3_turned_512", |x| {
        x.iter(|| b.run(&LayerStack).unwrap())
    });
    let p = Params::defaults(DetailTransfer.spec().params)
        .with("match_amplitude", ParamValue::Float(1.0))
        .with("slope_adapt", ParamValue::Float(1.0));
    let mut b = backend(&DetailTransfer, &p, 0);
    c.bench_function("detail_transfer_stats_512", |x| {
        x.iter(|| b.run(&DetailTransfer).unwrap())
    });
}

criterion_group!(compose, benches);
criterion_main!(compose);
