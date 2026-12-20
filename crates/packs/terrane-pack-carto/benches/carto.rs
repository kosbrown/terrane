//! Bench `carto`: the Map Sheet on 1024 x 1024 pixels of 16 m (the default world) through
//! `MemBackend` (default params, every style; whole-world context field for the labels), and
//! the vector contours (trace and simplify) of the SVG export on 2048 x 2048 pixels.
//!
//! ```sh
//! cargo bench --profile dev -p terrane-pack-carto --bench carto -- --quick
//! ```

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::ctx::MemBackend;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_carto::contour;
use terrane_pack_carto::map_sheet::{MapSheet, PARAMS, SPEC};
use terrane_pack_carto::style::STYLE_OPTIONS;

fn field(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        (1000.0
            + 600.0 * fmath::sin64(p.x / 900.0) * fmath::cos64(p.y / 1100.0)
            + 150.0 * fmath::sin64(p.x / 230.0 + p.y / 310.0)) as f32
    })
}

fn bench(c: &mut Criterion) {
    let w = WorldInfo::default();
    let r = w.grid_region(1024);
    let h = field(r.expand_px(1));
    let ctx = field(r);
    let mut g = c.benchmark_group("carto_1024");
    g.sample_size(10);
    for (id, label) in STYLE_OPTIONS {
        let p = Params::defaults(PARAMS).with("style", ParamValue::Enum((*id).into()));
        g.bench_function(*label, |b| {
            b.iter(|| {
                let mut m = MemBackend::new(&SPEC, r)
                    .with_params(&p)
                    .unwrap()
                    .input("height", h.clone())
                    .coarse_input("height", ctx.clone());
                m.run(&MapSheet).unwrap();
                black_box(m.output_field("color").unwrap());
            })
        });
    }
    g.finish();
    let big = field(w.grid_region(2048));
    let levels = contour::levels(0.0, 2000.0, 50.0).unwrap();
    let mut g = c.benchmark_group("carto_svg_2048");
    g.sample_size(10);
    g.bench_function("trace + simplify, 50 m", |b| {
        b.iter(|| {
            let cs = contour::trace(&big, &levels, &|| false).unwrap();
            let n: usize = cs
                .iter()
                .map(|c| contour::simplify(c, 4.0).points.len())
                .sum();
            black_box(n)
        })
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
