//! Bench `minerals`: `prepare` of MineralDeposits on a wavy ground at 1024 x 1024, with the shared reader.
//!
//! Run: `cargo bench -p terrane-pack-resources --bench minerals` (add `-- --quick` for a short run).

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::world::WorldInfo;
use terrane_pack_resources::minerals::MineralDeposits;

fn prepare(c: &mut Criterion) {
    let r = prepare_region(&WorldInfo::default(), 1024);
    let height = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(i64::from(x), i64::from(y)) / 2000.0;
        (300.0 * fmath::sin64(p.x) * fmath::cos64(p.y) + 40.0 * fmath::sin64(9.0 * p.x) + 200.0)
            as f32
    });
    c.bench_function("minerals/prepare_1024", |b| {
        b.iter(|| {
            let mut m = MemBackend::new(MineralDeposits.spec(), r).input("height", height.clone());
            black_box(m.run_prepare(&MineralDeposits).map(|s| s.bytes()).ok())
        });
    });
}

criterion_group!(benches, prepare);
criterion_main!(benches);
