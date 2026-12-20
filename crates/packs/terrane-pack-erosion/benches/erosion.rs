//! Bench `erosion`: the simulation kernels of the pack on 512 x 512 pixels of 16 m.
//!
//! `cargo bench -p terrane-pack-erosion --bench erosion`. The node speeds of the docs page
//! (`docs/nodes/erosion.md`) come from `tests/speed.rs`.
//!
//! - `stream_solve_512`: 24 iterations of stream power with deposition (one level).
//! - `thermal_run_512`: 50 iterations of the two-layer integer thermal kernel.
//! - `relax_512`: 50 iterations of the one-layer relaxation.
//! - `droplets_512`: one droplet run with the settings of Hydraulic Erosion's tile phase.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::region::Region;
use terrane_pack_erosion::droplets;
use terrane_pack_erosion::hydraulic::{KDT_PER_STRENGTH, drop_cfg};
use terrane_pack_erosion::stream::{StreamCfg, StreamIn, solve};
use terrane_pack_erosion::talus::{self, Grid, Layers, ThermalCfg};

fn region() -> Region {
    Region::on_grid(16.0, 0, 0, 512, 512)
}

/// Bumpy mountains with valleys (heights in metres).
fn terrain(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let (xf, yf) = (x as f32, y as f32);
        800.0
            + 2.0 * yf
            + 300.0 * fmath::sin(xf * 0.021) * fmath::cos(yf * 0.017)
            + 40.0 * fmath::sin(xf * 0.13 + yf * 0.07)
    })
}

fn stream(c: &mut Criterion) {
    let r = region();
    let h = terrain(r);
    let cfg = StreamCfg {
        kdt: KDT_PER_STRENGTH,
        m: 0.5,
        deposition: 1.0,
        iterations: 24,
        fine_iterations: 6,
        talus: 0.78,
        thermal_iterations: 8,
        collapse: false,
        seed: 1,
        base_res: 512,
        sim_res: 512,
        sea_level: -1e9,
    };
    c.bench_function("stream_solve_512", |b| {
        b.iter(|| {
            let inp = StreamIn {
                height: &h,
                hardness: None,
                rain: None,
                area: None,
                loose: None,
            };
            black_box(solve(&inp, &cfg, &mut |_| Ok(())).unwrap())
        })
    });
}

fn thermal(c: &mut Criterion) {
    let r = region();
    let h = terrain(r);
    let g = Grid {
        w: r.w as usize,
        h: r.h as usize,
        px: r.px,
    };
    let cfg = ThermalCfg::talus(0.65, 0.15);
    let deb = vec![0.0f32; h.data().len()];
    c.bench_function("thermal_run_512", |b| {
        b.iter(|| {
            let init = Layers::from_surface(h.data(), &deb);
            black_box(talus::run(g, &cfg, None, None, init, 50, |_| Ok(())).unwrap())
        })
    });
    c.bench_function("relax_512", |b| {
        b.iter(|| {
            black_box(talus::relax(g, h.data(), 0.65, 0.2, None, 50, None, |_| Ok(())).unwrap())
        })
    });
}

fn drops(c: &mut Criterion) {
    let r = region();
    let h = terrain(r);
    let cfg = drop_cfg(0.5, 3);
    c.bench_function("droplets_512", |b| {
        b.iter(|| black_box(droplets::run(r, h.data(), None, &cfg, |_| Ok(())).unwrap()))
    });
}

criterion_group!(benches, stream, thermal, drops);
criterion_main!(benches);
