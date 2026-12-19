//! Bench `kernels` (L1): max pyramid, horizon scan (half and full resolution), sun sweep, sky
//! table and picking, at 1, 2 and 4 threads.
//!
//! Run: `cargo bench -p terrane-light --bench kernels` (add `-- --quick` for a short run).
//! Divide the time by the pixel count in the group name for ns per pixel.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use glam::DVec3;
use std::hint::black_box;
use terrane_core::ctx::Quality;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::hash::hash_unit;
use terrane_core::region::Region;
use terrane_light::horizon::{HorizonParams, horizon_scan};
use terrane_light::pick::Picker;
use terrane_light::pyramid::MaxPyramid;
use terrane_light::sky::{Atmosphere, SkyTable};
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::{SunShadowParams, sun_shadow};

const THREADS: [u32; 3] = [1, 2, 4];

fn terrain(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let (x, y) = (x as i64, y as i64);
        200.0 * hash_unit(1, 0, x / 64, y / 64, 0)
            + 40.0 * hash_unit(1, 1, x / 8, y / 8, 0)
            + 2.0 * hash_unit(1, 2, x, y, 0)
    })
}

fn bench_kernels(c: &mut Criterion) {
    let size = 512u32;
    let out = Region::on_grid(1.0, 0, 0, size, size);
    let pad = out.expand_px(256);
    let h = terrain(pad);
    let big = Region::on_grid(1.0, 0, 0, 1024, 1024);
    let hb = terrain(big);
    let mut g = c.benchmark_group("light_kernels");
    g.sample_size(10);
    for &t in &THREADS {
        let pool = EvalPool::new("terrane-bench", t, 0).expect("pool");
        g.bench_with_input(BenchmarkId::new("max_pyramid_1024x1024", t), &t, |b, _| {
            b.iter(|| pool.install(|| black_box(MaxPyramid::build(&hb, 0).expect("pyr"))))
        });
        for (name, q) in [
            ("horizon_preview_half_512x512_r200", Quality::Preview),
            ("horizon_final_full_512x512_r200", Quality::Final),
        ] {
            let p = HorizonParams::for_quality(q, 200.0).with_halo(256);
            g.bench_with_input(BenchmarkId::new(name, t), &t, |b, _| {
                b.iter(|| {
                    pool.install(|| black_box(horizon_scan(&h, out, None, &p, None).expect("scan")))
                })
            });
        }
        let sp = SunShadowParams::new(SunDir::new(237.0, 18.0));
        g.bench_with_input(BenchmarkId::new("sun_sweep_1024x1024", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| black_box(sun_shadow(&hb, big, None, &sp, None).expect("sweep")))
            })
        });
        g.bench_with_input(BenchmarkId::new("sky_table_64x32", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| {
                    black_box(SkyTable::new(
                        SunDir::new(120.0, 20.0),
                        &Atmosphere::default(),
                    ))
                })
            })
        });
    }
    let picker = Picker::new(&hb).expect("picker");
    g.bench_function("pick_1000_rays_1024x1024", |b| {
        b.iter(|| {
            for i in 0..1000 {
                let x = (i % 40) as f64 * 25.0 + 3.0;
                let y = (i / 40) as f64 * 40.0 + 7.0;
                black_box(picker.pick(DVec3::new(x, y, 1000.0), DVec3::new(0.3, 0.2, -1.0)));
            }
        })
    });
    g.finish();
}

criterion_group!(benches, bench_kernels);
criterion_main!(benches);
