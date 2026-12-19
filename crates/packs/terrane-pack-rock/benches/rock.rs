//! Bench `rock`: Rock Masses and Gully Carve on a 256 x 256 request of 4 m pixels, without the
//! engine (the inputs of the nodes' plans are made up front).
//!
//! `cargo bench -p terrane-pack-rock --bench rock`
//!
//! - `rock_masses/default`: default parameters (spacing 300 m, roughness 2 m).
//! - `gully_carve/exact`: Keep scale 120 m (30 px, exact Gaussian path).
//! - `gully_carve/coarse`: Keep scale 400 m, the default (100 px, coarse path at level 2).

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::sync::Arc;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_rock::common::{Cancel, centre};
use terrane_pack_rock::gully::{self, GullyOp};
use terrane_pack_rock::masses::{self, MassesOp};

/// Hills of about 600 m relief (heights in metres).
fn height(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let (wx, wy) = centre(&r, x as usize, y as usize);
        let (u, v) = (wx as f32, wy as f32);
        600.0
            + 250.0 * fmath::sin(u * 0.0021) * fmath::cos(v * 0.0017)
            + 40.0 * fmath::sin(u * 0.013 + v * 0.007)
    })
}

fn bench(c: &mut Criterion) {
    let out = Region::on_grid(4.0, 1000, 700, 256, 256);
    let cancel = Cancel::default();
    let mp = Params::defaults(masses::SPEC.params);
    let m = MassesOp::new(&mp, 1).unwrap();
    let h = height(out);
    let g = height(m.anchor_region(out));
    c.bench_function("rock_masses/default", |b| {
        b.iter(|| black_box(m.run(&h, &g, None, out, &cancel).unwrap()))
    });
    for (name, keep) in [("exact", 120.0), ("coarse", 400.0)] {
        let p = Params::defaults(gully::SPEC.params).with("keep_scale", ParamValue::Float(keep));
        let op = GullyOp::new(&p, 1).unwrap();
        let hs: Vec<Arc<Field>> = op
            .plan(out)
            .into_iter()
            .filter(|q| q.input == "height")
            .map(|q| Arc::new(height(q.region)))
            .collect();
        c.bench_function(&format!("gully_carve/{name}"), |b| {
            b.iter(|| black_box(op.run(&hs, &[], out, &cancel).unwrap()))
        });
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
