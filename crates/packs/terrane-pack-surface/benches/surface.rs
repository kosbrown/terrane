//! Bench `surface`: every surface node and every Surface Style on a 256 x 256 request of 4 m
//! pixels, without the engine (the inputs of [`rule::plan`] are made up front).
//!
//! `cargo bench -p terrane-pack-surface --bench surface`
//!
//! - `<node>/exact`: Keep scale 120 m (30 px, exact Gaussian path).
//! - `<node>/coarse`: Keep scale 500 m, the default (125 px, coarse path at level 2).

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::sync::Arc;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::spec::NodeSpec;
use terrane_pack_surface::common::{Cancel, Common, centre};
use terrane_pack_surface::rule::{self, Chain, Source, Stage};
use terrane_pack_surface::surface_style::{self, STYLES, stage_op};
use terrane_pack_surface::{deposit_smooth, fine_detail, rock_joints, rock_layers, step_terraces};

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

fn source(c: &Chain, out: Region) -> Source {
    let mut s = Source {
        height: vec![],
        mask: vec![],
    };
    for q in rule::plan(c, out) {
        if q.input == "height" {
            s.height.push(Arc::new(height(q.region)));
        }
    }
    s
}

fn single(spec: &NodeSpec, keep: f64) -> Chain {
    let p = Params::normalize(
        spec.params,
        &Params::defaults(spec.params).with("keep_scale", ParamValue::Float(keep)),
    )
    .unwrap();
    Chain {
        stages: vec![Stage {
            op: stage_op(spec, &p, 1).unwrap(),
            common: Common::from_params(&p).unwrap(),
        }],
        keep_m: keep,
    }
}

fn style(id: &str, keep: f64) -> Chain {
    let p = Params::defaults(surface_style::SPEC.params)
        .with("style", ParamValue::Enum(id.into()))
        .with("keep_scale", ParamValue::Float(keep));
    let p = Params::normalize(surface_style::SPEC.params, &p).unwrap();
    surface_style::chain(&p, 1).unwrap()
}

fn bench_chain(c: &mut Criterion, name: &str, make: &dyn Fn(f64) -> Chain) {
    let out = Region::on_grid(4.0, 100, 60, 256, 256);
    for (path, keep) in [("exact", 120.0), ("coarse", 500.0)] {
        let ch = make(keep);
        let src = source(&ch, out);
        c.bench_function(&format!("{name}/{path}"), |b| {
            b.iter(|| black_box(rule::run(&ch, out, &src, &Cancel::default()).unwrap()));
        });
    }
}

fn nodes(c: &mut Criterion) {
    for spec in [
        &rock_layers::SPEC,
        &rock_joints::SPEC,
        &fine_detail::SPEC,
        &deposit_smooth::SPEC,
        &step_terraces::SPEC,
    ] {
        let name = spec.type_id.trim_start_matches("surface.");
        bench_chain(c, name, &|k| single(spec, k));
    }
    for (id, _) in STYLES {
        bench_chain(c, &format!("style_{id}"), &|k| style(id, k));
    }
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = nodes
}
criterion_main!(benches);
