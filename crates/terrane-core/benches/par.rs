//! Bench `par` (MT1a): ops::par helpers at 1, 2 and 4 threads.
//!
//! Run: `cargo bench -p terrane-core --bench par` (add `-- --quick` for a short run).

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::{fmath, hash::hash_unit, par};
use terrane_core::region::Region;

const THREADS: [u32; 3] = [1, 2, 4];
const SIZE: u32 = 1024;

fn bench_par(c: &mut Criterion) {
    let pools: Vec<EvalPool> = THREADS
        .iter()
        .map(|&n| EvalPool::new("terrane-bench", n, 0).expect("pool"))
        .collect();
    let region = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
    let src = Field::from_fn(FieldKind::Height, region, |x, y, _| {
        hash_unit(1, 0, x as i64, y as i64, 0)
    });
    let keys: Vec<(u32, u32)> = (0..1_000_000u32)
        .map(|i| ((hash_unit(2, 0, i as i64, 0, 0) * 1000.0) as u32, i))
        .collect();

    let mut g = c.benchmark_group("par");
    g.sample_size(10);
    for pool in &pools {
        let t = pool.threads();
        g.bench_with_input(BenchmarkId::new("map_reduce_sum_1024", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| {
                    par::map_reduce(
                        SIZE,
                        |rows| {
                            let mut s = 0.0f32;
                            for y in rows {
                                s += src.row(y).iter().sum::<f32>();
                            }
                            s
                        },
                        |a, b| a + b,
                    )
                })
            })
        });
        g.bench_with_input(BenchmarkId::new("for_rows_mut_sin_1024", t), &t, |b, _| {
            let mut out = Field::new(FieldKind::Height, region);
            b.iter(|| {
                pool.install(|| {
                    par::for_rows_mut(&mut out, |rows, vals| {
                        let w = SIZE as usize;
                        for (k, y) in rows.enumerate() {
                            let s = src.row(y);
                            for x in 0..w {
                                vals[k * w + x] = fmath::sin(s[x] * 6.0) * fmath::exp(-s[x]);
                            }
                        }
                    })
                });
                black_box(out.data()[0])
            })
        });
        g.bench_with_input(BenchmarkId::new("sort_by_key_1m", t), &t, |b, _| {
            b.iter(|| {
                let mut v = keys.clone();
                pool.install(|| par::sort_by_key(&mut v, |p| p.0));
                black_box(v[0])
            })
        });
    }
    g.finish();
}

criterion_group!(benches, bench_par);
criterion_main!(benches);
