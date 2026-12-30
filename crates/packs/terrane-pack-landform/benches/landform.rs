//! Bench `landform` (N02): Landform kinds and the Plane on 512 x 512 regions at 1 and 4 threads.
//!
//! Run: `cargo bench -p terrane-pack-landform --bench landform` (add `-- --quick` for a short
//! run, or a filter such as `peak`).
//!
//! - `inside/<kind>`: a 512 x 512 region of 12 m pixels around the world centre, almost all of it
//!   inside the default footprint (radius 3,000 m): the cost of the landform itself.
//! - `world/peak`: the whole default world at 512 x 512 (32 m pixels); most pixels are outside
//!   the footprint, where only the warp, the outline noise and the distance run.
//! - `plane`: the Plane on the world.
//! - `volcano/<shape>`: each shape of the Volcano on the same region as `inside`.
//!
//! ns per pixel = time / 262,144. Results are in `docs/nodes/landform.md`.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::threads::EvalPool;
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_landform::landform::{Landform, SPEC};
use terrane_pack_landform::plane::Plane;
use terrane_pack_landform::shape::Kind;
use terrane_pack_landform::volcano::{self, Volcano};

const SIZE: u32 = 512;

fn run(node: &dyn Node, p: &Params, r: Region) {
    let mut b = MemBackend::new(node.spec(), r)
        .with_params(p)
        .expect("params");
    b.run(node).expect("eval");
    black_box(b.take_outputs());
}

fn bench(c: &mut Criterion) {
    let pools: Vec<EvalPool> = [1u32, 4]
        .iter()
        .map(|&n| EvalPool::new("terrane-bench", n, 0).expect("pool"))
        .collect();
    let inside = Region::on_grid(12.0, 683 - 256, 683 - 256, SIZE, SIZE);
    let world = WorldInfo::default().grid_region(SIZE);
    let mut g = c.benchmark_group("landform");
    g.sample_size(10);
    for pool in &pools {
        let t = pool.threads();
        for k in Kind::ALL {
            let p = Params::defaults(SPEC.params).with("kind", ParamValue::Enum(k.id().into()));
            g.bench_with_input(
                BenchmarkId::new(format!("inside/{}", k.id()), t),
                &t,
                |b, _| b.iter(|| pool.install(|| run(&Landform, &p, inside))),
            );
        }
        for s in volcano::Shape::ALL {
            let shape = ParamValue::Enum(s.id().into());
            let p = Params::defaults(volcano::SPEC.params).with("shape", shape);
            g.bench_with_input(
                BenchmarkId::new(format!("volcano/{}", s.id()), t),
                &t,
                |b, _| b.iter(|| pool.install(|| run(&Volcano, &p, inside))),
            );
        }
        let p = Params::defaults(SPEC.params);
        g.bench_with_input(BenchmarkId::new("world/peak", t), &t, |b, _| {
            b.iter(|| pool.install(|| run(&Landform, &p, world)))
        });
        let pp = Params::defaults(terrane_pack_landform::plane::SPEC.params);
        g.bench_with_input(BenchmarkId::new("plane", t), &t, |b, _| {
            b.iter(|| pool.install(|| run(&Plane, &pp, world)))
        });
    }
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
