//! Bench `ops` (M3): core operations without a bench of their own. Rows: `talus_fill` (HL17) on
//! a 1024 x 1024 output with scattered seeds and a 64 px reach, at 1 and 4 threads (the march is
//! sequential; the two rows show that the pool does not change its speed).
//!
//! Run: `cargo bench -p terrane-core --bench ops` (add `-- --quick` for a short run).

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::hash::hash_unit;
use terrane_core::ops::talus_fill::TalusFill;
use terrane_core::region::Region;

const THREADS: [u32; 2] = [1, 4];
/// Output side in pixels.
const SIZE: u32 = 1024;
/// Pixel size in metres.
const PX: f64 = 1.0;
/// Reach in metres (64 px).
const REACH_M: f64 = 64.0;
/// Slope limit, rise per metre (about 35 degrees, a scree slope).
const TALUS: f64 = 0.7;
/// Share of pixels that are seeds.
const SEED_SHARE: f32 = 0.001;

fn bench_talus_fill(c: &mut Criterion) {
    let fill = TalusFill::new(TALUS, REACH_M).expect("settings");
    let out = Region::on_grid(PX, 0, 0, SIZE, SIZE);
    let source = out.expand_px(fill.halo_px(PX));
    let heights = Field::from_fn(FieldKind::Height, source, |x, y, _| {
        100.0 * hash_unit(11, 0, x as i64 / 16, y as i64 / 16, 0)
    });
    let seeds = Field::from_fn(FieldKind::Mask, source, |x, y, _| {
        if hash_unit(11, 1, x as i64, y as i64, 0) < SEED_SHARE {
            1.0
        } else {
            0.0
        }
    });
    let mut group = c.benchmark_group("ops");
    group.sample_size(10);
    for threads in THREADS {
        let pool = EvalPool::new("bench-ops", threads, 0).expect("pool");
        group.bench_with_input(
            BenchmarkId::new("talus_fill_1024_reach64", threads),
            &threads,
            |b, _| {
                b.iter(|| {
                    pool.install(|| black_box(fill.run(&heights, &seeds, out).expect("fill")))
                })
            },
        );
    }
    group.finish();
}

criterion_group!(benches, bench_talus_fill);
criterion_main!(benches);
