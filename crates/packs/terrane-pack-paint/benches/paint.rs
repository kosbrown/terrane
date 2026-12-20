//! Bench `paint` (N05): Paint Mask and Sketch Height on the whole default world at 512 x 512
//! (32 m pixels), at 1 and 4 threads.
//!
//! Run: `cargo bench -p terrane-pack-paint --bench paint` (add `-- --quick` for a short run).
//!
//! The layer is a painting session: 40 strokes of 60 points each (about 3-6 km long), radius
//! 250-1,450 m, ops in turn. ns per pixel = time / 262,144. Results are in `docs/nodes/paint.md`.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::ctx::MemBackend;
use terrane_core::data::ResourceId;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::{fmath, hash};
use terrane_core::paint::{PaintLayer, PaintOp, Stroke};
use terrane_core::params::{ParamValue, Params};
use terrane_core::world::WorldInfo;
use terrane_pack_paint::{paint_mask, sketch_height};

const SIZE: u32 = 512;
const STROKES: u32 = 40;
const POINTS: u32 = 60;

fn rnd(i: u32, k: u32) -> f64 {
    hash::to_unit(hash::hash(7, k, i as i64, 0, 0)) as f64
}

fn layer(height: bool) -> PaintLayer {
    let ops = [
        PaintOp::Add,
        PaintOp::MaxWith,
        PaintOp::Subtract,
        PaintOp::Paint,
        PaintOp::FlattenTo,
    ];
    let mut l = PaintLayer::new();
    for i in 0..STROKES {
        let (mut x, mut y) = (1000.0 + 14000.0 * rnd(i, 1), 1000.0 + 14000.0 * rnd(i, 2));
        let mut dir = std::f64::consts::TAU * rnd(i, 3);
        let mut pts = Vec::new();
        for j in 0..POINTS {
            pts.push([x, y]);
            dir += 0.3 * (rnd(i * POINTS + j, 4) - 0.5);
            let (s, c) = fmath::sin_cos64(dir);
            x += 80.0 * c;
            y += 80.0 * s;
        }
        let op = ops[i as usize % ops.len()];
        let value = if height {
            100.0 + 600.0 * rnd(i, 5)
        } else {
            0.5 + 0.5 * rnd(i, 5)
        };
        let st = Stroke::new(op, pts, 250.0 + 1200.0 * rnd(i, 6))
            .hardness(0.3)
            .value(value as f32);
        l.push(st).expect("stroke");
    }
    l
}

fn run(node: &dyn Node, p: &Params, b: MemBackend) {
    let mut b = b.with_params(p).expect("params");
    b.run(node).expect("eval");
    black_box(b.take_outputs());
}

fn bench(c: &mut Criterion) {
    let pools: Vec<EvalPool> = [1u32, 4]
        .iter()
        .map(|&n| EvalPool::new("terrane-bench", n, 0).expect("pool"))
        .collect();
    let world = WorldInfo::default();
    let r = world.grid_region(SIZE);
    let mask = layer(false).to_resource().expect("resource");
    let height = layer(true).to_resource().expect("resource");
    let base = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + y) as f32 * 2.0);
    let rid = ResourceId(1);
    let mut g = c.benchmark_group("paint");
    g.sample_size(10);
    for pool in &pools {
        let t = pool.threads();
        for feather in [0.0, 300.0, 3000.0] {
            let p = Params::defaults(paint_mask::SPEC.params)
                .with("strokes", ParamValue::Paint(Some(rid)))
                .with("feather", ParamValue::Float(feather));
            let id = format!("paint_mask_feather_{feather}");
            g.bench_with_input(BenchmarkId::new(id, t), &t, |b, _| {
                b.iter(|| {
                    pool.install(|| {
                        let mb = MemBackend::new(&paint_mask::SPEC, r).resource(rid, mask.clone());
                        run(&paint_mask::PaintMask, &p, mb)
                    })
                })
            });
        }
        for nat in [0.0, 0.5] {
            let p = Params::defaults(sketch_height::SPEC.params)
                .with("strokes", ParamValue::Paint(Some(rid)))
                .with("naturalize", ParamValue::Float(nat));
            let id = format!("sketch_height_naturalize_{nat}");
            g.bench_with_input(BenchmarkId::new(id, t), &t, |b, _| {
                b.iter(|| {
                    pool.install(|| {
                        let mb = MemBackend::new(&sketch_height::SPEC, r)
                            .resource(rid, height.clone())
                            .input("height", base.clone());
                        run(&sketch_height::SketchHeight, &p, mb)
                    })
                })
            });
        }
    }
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
