//! Bench `datamaps`: the datamaps nodes on 512 x 512 pixels of 16 m through `MemBackend`
//! (default params, `Quality::Final`; the far-field nodes with a whole-world context field).
//!
//! ```sh
//! cargo bench --profile dev -p terrane-pack-datamaps --bench datamaps -- --quick
//! ```

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::ctx::{MemBackend, Quality};
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_pack_datamaps::{
    curvature, direction_hue, occlusion, slope, soil_cover, sun_exposure, sun_shadow,
};

const PX: f64 = 16.0;

fn field(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        (1000.0
            + 600.0 * fmath::sin64(p.x / 900.0) * fmath::cos64(p.y / 1100.0)
            + 150.0 * fmath::sin64(p.x / 230.0 + p.y / 310.0)) as f32
    })
}

fn bench(c: &mut Criterion) {
    let r = Region::on_grid(PX, 0, 0, 512, 512);
    let ctx = field(Region::on_grid(PX * 2.0, -10, -10, 276, 276));
    let nodes: Vec<Box<dyn Node>> = vec![
        Box::new(slope::Slope),
        Box::new(curvature::Curvature),
        Box::new(occlusion::Occlusion),
        Box::new(sun_shadow::SunShadow),
        Box::new(sun_exposure::SunExposure),
        Box::new(soil_cover::SoilCover),
        Box::new(direction_hue::DirectionHue),
    ];
    let mut g = c.benchmark_group("datamaps_512");
    g.sample_size(10);
    for n in nodes {
        let p = Params::defaults(n.spec().params);
        let halo = (n.halo_m(&p, PX, "height") / PX).ceil() as u32;
        let h = field(r.expand_px(halo));
        g.bench_function(n.spec().label, |b| {
            b.iter(|| {
                let mut m = MemBackend::new(n.spec(), r)
                    .with_params(&p)
                    .unwrap()
                    .with_quality(Quality::Final)
                    .input("height", h.clone());
                if !n.spec().context_inputs.is_empty() {
                    m = m.coarse_input("height", ctx.clone());
                }
                m.run(n.as_ref()).unwrap();
                black_box(m.take_outputs())
            })
        });
    }
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
