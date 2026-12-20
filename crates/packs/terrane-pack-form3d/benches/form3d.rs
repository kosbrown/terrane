//! Bench `form3d`: the four nodes on a 256 x 256 request of 4 m pixels through `MemBackend`
//! (inputs made up front from the nodes' declared regions).
//!
//! `cargo bench -p terrane-pack-form3d --bench form3d`
//!
//! - `volume_displace/noise`, `volume_displace/pattern`: defaults (12 m), and the triplanar
//!   cells pattern.
//! - `pattern/masonry`, `pattern/cells`: the cheapest and a costly kind.
//! - `sphere_noise/default`: 7 octaves of 3D gradient noise; `sphere_noise/warp`: plus warp.
//! - `variant/default`: layout 120 m (exact low-pass), shift 400 m.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::ctx::MemBackend;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{Node, plan_inputs};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_form3d::common::centre;
use terrane_pack_form3d::{displace, pattern, sphere, variant};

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

fn run(node: &dyn Node, p: &Params, out: Region, input: bool) {
    let spec = node.spec();
    let w = WorldInfo::default();
    let mut b = MemBackend::new(spec, out).with_params(p).unwrap();
    if input {
        let reqs = plan_inputs(node, &Params::normalize(spec.params, p).unwrap(), out, &w);
        let f = height(reqs[0].region);
        b = b
            .input("height", f.clone())
            .fetch_source("height", f)
            .declare_plan(node);
    }
    b.run(node).unwrap();
    black_box(b.outputs());
}

fn bench(c: &mut Criterion) {
    let out = Region::on_grid(4.0, 1000, 700, 256, 256);
    let vd = Params::defaults(displace::SPEC.params);
    c.bench_function("volume_displace/noise", |b| {
        b.iter(|| run(&displace::VolumeDisplace, &vd, out, true))
    });
    let vp = vd
        .clone()
        .with("source", ParamValue::Enum("pattern".into()));
    c.bench_function("volume_displace/pattern", |b| {
        b.iter(|| run(&displace::VolumeDisplace, &vp, out, true))
    });
    for kind in ["masonry", "cells"] {
        let p = Params::defaults(pattern::SPEC.params)
            .with("pattern", ParamValue::Enum(kind.into()))
            .with("tile_size", ParamValue::Float(512.0));
        c.bench_function(&format!("pattern/{kind}"), |b| {
            b.iter(|| run(&pattern::PatternNode, &p, out, false))
        });
    }
    let sp = Params::defaults(sphere::SPEC.params);
    c.bench_function("sphere_noise/default", |b| {
        b.iter(|| run(&sphere::SphereNoise, &sp, out, false))
    });
    let sw = sp.clone().with("warp", ParamValue::Float(500.0));
    c.bench_function("sphere_noise/warp", |b| {
        b.iter(|| run(&sphere::SphereNoise, &sw, out, false))
    });
    let vv = Params::defaults(variant::SPEC.params);
    c.bench_function("variant/default", |b| {
        b.iter(|| run(&variant::Variant, &vv, out, true))
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
