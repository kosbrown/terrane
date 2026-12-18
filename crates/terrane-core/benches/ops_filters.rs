//! Bench `ops_filters` (E2): blur, gradient, curvature, distance, sdf, raster and the volume rule
//! on 1024 x 1024 fields, at 1 and 4 threads.
//!
//! Run: `cargo bench -p terrane-core --bench ops_filters` (add `-- --quick` for a short run).

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use glam::{DVec2, DVec3};
use std::hint::black_box;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::gradient::Curvature;
use terrane_core::ops::sdf::{Polyline, SegmentGrid};
use terrane_core::ops::{blur, distance, gradient, hash::hash_unit, raster, sdf, volume};
use terrane_core::region::Region;

const THREADS: [u32; 2] = [1, 4];
const SIZE: u32 = 1024;

fn bench_filters(c: &mut Criterion) {
    let out = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
    let pad = out.expand_px(64);
    let height = Field::from_fn(FieldKind::Height, pad, |x, y, _| {
        100.0 * hash_unit(1, 0, x as i64 / 8, y as i64 / 8, 0)
            + hash_unit(1, 1, x as i64, y as i64, 0)
    });
    let mask = Field::from_fn(FieldKind::Mask, pad, |x, y, _| {
        if hash_unit(2, 0, x as i64, y as i64, 0) > 0.999 {
            1.0
        } else {
            0.0
        }
    });
    let cand = Field::from_fn(FieldKind::Height, pad, |x, y, _| {
        height.get(x, y, 0).unwrap_or(0.0).floor()
    });
    let pts: Vec<DVec2> = (0..200)
        .map(|i| {
            DVec2::new(
                (i as f64 * 5.1) % 1024.0,
                512.0 + 300.0 * (hash_unit(3, 0, i, 0, 0) as f64 - 0.5),
            )
        })
        .collect();
    let grid = SegmentGrid::new(&[Polyline::new(pts, true)], 32.0).expect("grid");
    // A 256 x 256 grid mesh over the field: 131,072 triangles.
    let n = 256u32;
    let step = SIZE as f64 / n as f64;
    let mut pos = Vec::new();
    for y in 0..=n {
        for x in 0..=n {
            let z = hash_unit(4, 0, x as i64, y as i64, 0) as f64 * 50.0;
            pos.push(DVec3::new(x as f64 * step, y as f64 * step, z));
        }
    }
    let mut tris = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let i = y * (n + 1) + x;
            tris.push([i, i + 1, i + n + 2]);
            tris.push([i, i + n + 2, i + n + 1]);
        }
    }

    let mut g = c.benchmark_group("ops_filters_1024");
    g.sample_size(10);
    for &t in &THREADS {
        let pool = EvalPool::new("terrane-bench", t, 0).expect("pool");
        let run = |name: &str, g: &mut criterion::BenchmarkGroup<'_, _>, f: &(dyn Fn() + Sync)| {
            g.bench_with_input(BenchmarkId::new(name, t), &t, |b, _| {
                b.iter(|| pool.install(f))
            });
        };
        run("blur_sigma4", &mut g, &|| {
            black_box(blur::gaussian(&height, out, 4.0).expect("blur"));
        });
        run("blur_sigma16", &mut g, &|| {
            black_box(blur::gaussian(&height, out, 16.0).expect("blur"));
        });
        run("gradient", &mut g, &|| {
            black_box(gradient::gradient(&height, out).expect("gradient"));
        });
        run("curvature_profile", &mut g, &|| {
            black_box(gradient::curvature(&height, out, Curvature::Profile).expect("curv"));
        });
        run("edt_band32", &mut g, &|| {
            black_box(distance::edt_banded(&mask, out, 0.5, 32.0).expect("edt"));
        });
        run("sdf_distance_field", &mut g, &|| {
            black_box(sdf::distance_field(&grid, out));
        });
        run("raster_131k_tris", &mut g, &|| {
            black_box(raster::rasterize(&pos, &tris, out, 0.0).expect("raster"));
        });
        run("volume_keep16", &mut g, &|| {
            let d = volume::masked_delta(&height, &cand, Some(&mask), None, 1.0).expect("delta");
            black_box(volume::preserve(&height, &d, out, 16.0).expect("volume"));
        });
    }
    g.finish();
}

criterion_group!(benches, bench_filters);
criterion_main!(benches);
